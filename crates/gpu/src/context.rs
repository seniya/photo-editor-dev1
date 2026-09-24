//! 헤드리스 GPU 컨텍스트.
//!
//! 창(surface) 없이 GPU를 쓴다. 계산 결과를 화면에 그리는 대신 메모리로 읽어오므로,
//! 디스플레이가 없는 환경이나 SSH 세션에서도 파이프라인을 실행하고 검증할 수 있다.
//! 이 선택의 배경은 ADR-0005에 있다.

use std::fmt;
use std::mem::ManuallyDrop;
use std::sync::Mutex;

/// Vulkan 인스턴스·디바이스의 생성과 해제를 프로세스 전역에서 한 번에 하나만 수행한다.
///
/// 2026-09 Linux(Vulkan 로더 1.3.275, NVIDIA 535)에서 두 결함을 코어 덤프로 확인했다.
/// 한 스레드가 `vkCreateInstance`로 ICD를 불러오는 동안 다른 스레드의
/// `vkEnumerateInstanceExtensionProperties`가 null 함수 포인터를 호출해 SIGSEGV가 났고,
/// 여러 스레드가 동시에 `vkDestroyDevice`/`vkDestroyInstance`를 호출하면 드라이버 내부
/// 스레드 join과 로더 뮤텍스가 서로 기다려 멈췄다. 앱은 컨텍스트를 한 번만 만들지만
/// 테스트 하네스와 작업자 스레드는 겹칠 수 있으므로 수명 경계를 직렬화한다.
/// 생성·해제 외의 GPU 사용은 이 락을 잡지 않는다.
static DEVICE_LIFECYCLE: Mutex<()> = Mutex::new(());

/// 수명 락을 얻는다. 다른 스레드의 패닉으로 오염되어도 직렬화 목적은 그대로 유효하다.
fn lifecycle_lock() -> std::sync::MutexGuard<'static, ()> {
    DEVICE_LIFECYCLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 프로세스 공용 wgpu 인스턴스. 같은 설정(백엔드·Dx12 컴파일러)이면 재사용하고 해제하지 않는다.
///
/// 2026-09-23 검사 교착 코어에서, 한 스레드의 새 인스턴스 생성
/// (`vkEnumerateInstanceExtensionProperties`가 NVIDIA EGL 코어를 초기화)과 다른 스레드들의
/// 기존 디바이스 작업(`vkAllocateMemory`·`vkCreateComputePipelines`)이 드라이버 내부 뮤텍스를
/// 서로 반대 순서로 잡아 멈췄다. 수명 락은 생성끼리만 직렬화하므로 이 경우를 막지 못한다.
/// 앱도 썸네일·출력 작업자가 UI 사용 중에 두 번째 컨텍스트를 만든다. 인스턴스 생성을 첫
/// 컨텍스트 한 번으로 줄이면, 이후 컨텍스트는 이미 초기화된 드라이버에서 디바이스만 만든다.
/// ADR-0116.
static SHARED_INSTANCE: Mutex<Option<(String, wgpu::Instance)>> = Mutex::new(None);

/// 설정 키가 같은 공용 인스턴스를 돌려주고, 없으면 만든다. 수명 락 안에서 호출한다.
fn shared_instance(key: String, descriptor: &wgpu::InstanceDescriptor) -> wgpu::Instance {
    let mut shared = SHARED_INSTANCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((existing, instance)) = shared.as_ref()
        && *existing == key
    {
        eprintln!("GPU 시작: 공용 인스턴스 재사용");
        return instance.clone();
    }
    let instance = startup_step("인스턴스", || wgpu::Instance::new(descriptor));
    // 설정이 바뀐 경우 이전 인스턴스는 다른 컨텍스트가 쥔 사본으로만 남는다.
    *shared = Some((key, instance.clone()));
    instance
}

/// 시작 중 막힌 구간을 리디렉션된 로그에도 즉시 남긴다. 완료 표시는 정상 반환 뒤에만 쓴다.
pub fn startup_step<T>(label: &str, work: impl FnOnce() -> T) -> T {
    use std::io::Write;
    eprintln!("GPU 시작: {label} 준비");
    let _ = std::io::stderr().flush();
    let started = std::time::Instant::now();
    let result = work();
    eprintln!(
        "GPU 시작: {label} 반환 ({:.3}s)",
        started.elapsed().as_secs_f64()
    );
    result
}

/// 이 변수가 설정되면 GPU 어댑터 부재를 **건너뜀이 아니라 실패로** 처리한다.
///
/// [`GpuContext::for_tests`]가 읽는다. 드라이버를 설치한 CI 잡에서 설정해,
/// 테스트가 조용히 건너뛴 채 초록색이 되는 것을 막는 용도다.
pub const REQUIRE_GPU_ENV: &str = "PHOTO_REQUIRE_GPU";

/// GPU 초기화 중 발생할 수 있는 오류.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuError {
    /// 사용 가능한 어댑터가 없다. 드라이버가 없거나 백엔드가 비활성인 상태다.
    NoAdapter,
    /// 어댑터는 있으나 디바이스를 만들 수 없다.
    DeviceUnavailable(String),
    /// 요청한 작업이 디바이스 한계를 넘는다.
    ExceedsLimits {
        /// 무엇이 한계를 넘었는지 설명.
        what: String,
        /// 요청한 값.
        requested: u32,
        /// 디바이스가 허용하는 최댓값.
        limit: u32,
    },
}

impl fmt::Display for GpuError {
    /// 사용자에게 보여줄 수 있는 수준의 설명을 낸다.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter => f.write_str(concat!(
                "사용 가능한 GPU 어댑터가 없습니다 ",
                "(WGPU_BACKEND를 설정했다면 그 백엔드가 이 기계에 없는 것일 수 있습니다)",
            )),
            Self::DeviceUnavailable(msg) => write!(f, "GPU 디바이스를 만들 수 없습니다: {msg}"),
            Self::ExceedsLimits {
                what,
                requested,
                limit,
            } => write!(
                f,
                "{what}이(가) 디바이스 한계를 초과합니다: 요청 {requested}, 한계 {limit}"
            ),
        }
    }
}

impl std::error::Error for GpuError {}

/// 선택된 어댑터의 성격.
///
/// **성능 수치의 유효성을 판단하는 근거**이므로 반드시 함께 기록한다. 소프트웨어
/// 래스터라이저에서 측정한 값은 GPU 성능과 무상관이며, 게이트 판정에 쓸 수 없다
/// (ADR-0005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterClass {
    /// 물리 GPU. 성능 측정이 유효하다.
    Hardware,
    /// CPU 소프트웨어 렌더러(llvmpipe 등). **성능 측정이 무효하다.**
    Software,
}

impl AdapterClass {
    /// 이 어댑터에서 측정한 성능 수치를 게이트 판정에 쓸 수 있는지 여부.
    pub fn is_performance_valid(&self) -> bool {
        matches!(self, Self::Hardware)
    }
}

/// 헤드리스 GPU 컨텍스트.
#[derive(Clone)]
pub struct GpuContext {
    /// 인스턴스를 들고 있어야 하는 이유는 **서피스가 인스턴스에서 만들어지기**
    /// 때문이다. 헤드리스 경로에서는 필요 없었으나, 창에 그리려면 같은 인스턴스로
    /// 서피스를 만들어야 어댑터·디바이스와 호환된다.
    ///
    /// 네 핸들은 [`Drop`]에서 수명 락을 잡은 채 해제하려고 `ManuallyDrop`으로 둔다.
    instance: ManuallyDrop<wgpu::Instance>,
    /// 서피스 능력 조회(`get_capabilities`)에 어댑터가 필요하다.
    adapter: ManuallyDrop<wgpu::Adapter>,
    device: ManuallyDrop<wgpu::Device>,
    queue: ManuallyDrop<wgpu::Queue>,
    adapter_name: String,
    driver: String,
    compiler: String,
    backend: wgpu::Backend,
    class: AdapterClass,
    limits: wgpu::Limits,
    /// [`GpuContext::release_with`]가 이미 핸들을 놓았는지. 참이면 `Drop`은 아무것도 하지 않는다.
    released: bool,
}

impl fmt::Debug for GpuContext {
    /// 진단에 필요한 요약만 노출한다.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuContext")
            .field("adapter", &self.adapter_name)
            .field("backend", &self.backend)
            .field("class", &self.class)
            .finish()
    }
}

impl GpuContext {
    /// 이 컨텍스트에 기대는 GPU 자원(`dependents`)을 수명 락 안에서 **먼저** 놓고 컨텍스트를 놓는다.
    ///
    /// wgpu 자원은 디바이스를 참조 계수로 붙잡는다. 컨텍스트를 먼저 놓으면 실제 `vkDestroyDevice`는
    /// 나중에 마지막 자원을 놓는 곳에서 **락 밖**으로 일어나, 다른 스레드의 생성·해제와 겹칠 수 있다
    /// (ADR-0110의 교착 조건). 구조체 필드는 선언 순서로, 튜플은 앞 요소부터 해제되므로 그 순서에
    /// 기대지 말고 이 함수로 해제 순서를 명시한다(ADR-0122). 복제본이 남아 있으면 이 호출은 참조 수만
    /// 줄이며, 마지막 복제본의 해제가 같은 방식으로 락 안에서 디바이스를 파괴한다.
    pub fn release_with<T>(mut self, dependents: T) {
        let _lifecycle = lifecycle_lock();
        drop(dependents);
        // SAFETY: 핸들은 여기서 한 번만 놓고, `released`로 `Drop`의 두 번째 해제를 막는다.
        unsafe { self.release_handles() };
        self.released = true;
    }

    /// 큐→디바이스→어댑터→인스턴스 순서로 핸들을 놓는다. 호출 측이 수명 락을 잡고 있어야 한다.
    ///
    /// # Safety
    /// 한 컨텍스트에서 한 번만 호출해야 하며, 이후 핸들에 접근하면 안 된다.
    unsafe fn release_handles(&mut self) {
        // SAFETY: 호출 측이 한 번만 부르고 이후 접근하지 않는다고 보장한다.
        unsafe {
            ManuallyDrop::drop(&mut self.queue);
            ManuallyDrop::drop(&mut self.device);
            ManuallyDrop::drop(&mut self.adapter);
            ManuallyDrop::drop(&mut self.instance);
        }
    }
}

impl Drop for GpuContext {
    /// 수명 락을 잡고 큐→디바이스→어댑터→인스턴스 순서로 핸들을 놓는다.
    ///
    /// 복제본이 남아 있으면 이 해제는 참조 수만 줄인다. 마지막 복제본의 해제가 실제
    /// `vkDestroyDevice`/`vkDestroyInstance`를 부르며, 그 호출이 락 안에서 일어난다.
    /// 컨텍스트보다 오래 사는 텍스처·파이프라인이 마지막 참조를 쥐면 그 해제는 락 밖에서
    /// 일어나므로, 자원을 가진 소유자는 [`GpuContext::release_with`]로 해제 순서를 명시한다.
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let _lifecycle = lifecycle_lock();
        // SAFETY: 각 필드는 이 drop에서 정확히 한 번만 해제하고 이후 접근하지 않는다.
        unsafe { self.release_handles() };
    }
}

impl GpuContext {
    /// 사용 가능한 어댑터로 헤드리스 컨텍스트를 만든다.
    ///
    /// 하드웨어 GPU를 우선하고, 없으면 소프트웨어 렌더러로 되돌아간다. 되돌아간
    /// 경우 [`Self::class`]가 [`AdapterClass::Software`]가 되므로 호출 측이 성능
    /// 수치의 유효성을 판단할 수 있다.
    ///
    /// # 백엔드 고르기
    ///
    /// 기본값은 플랫폼이 제공하는 백엔드 전체이며, 그중 하드웨어 어댑터가 먼저
    /// 잡힌다. `WGPU_BACKEND` 환경 변수로 좁힐 수 있다(`dx12`, `vulkan`, `metal`,
    /// `gl`, 쉼표로 여러 개).
    ///
    /// 이 통로가 필요한 이유는 **측정**이다. Windows에는 Vulkan과 D3D12가 함께
    /// 있어 자동 선택이 Vulkan을 잡을 수 있는데, 우리가 Windows에서 배포할 때
    /// 실제로 타는 경로는 D3D12다. 두 백엔드를 같은 기계에서 따로 재 볼 수 없으면
    /// 성능 게이트 판정의 근거가 되지 못한다.
    pub fn new() -> Result<Self, GpuError> {
        // from_env_or_default는 WGPU_BACKEND를 읽는다. default()는 읽지 않으므로
        // 환경 변수가 조용히 무시된다 — 측정자가 백엔드를 바꿨다고 착각하기 쉬운
        // 형태라 반드시 이쪽을 써야 한다.
        let mut descriptor = wgpu::InstanceDescriptor::from_env_or_default();
        crate::compiler::configure(
            &mut descriptor,
            cfg!(target_os = "windows"),
            std::env::var("WGPU_DX12_COMPILER").ok().as_deref(),
            &std::env::current_exe().map_err(|e| GpuError::DeviceUnavailable(e.to_string()))?,
        )
        .map_err(GpuError::DeviceUnavailable)?;
        let compiler = format!("{:?}", descriptor.backend_options.dx12.shader_compiler);
        if descriptor.backends.contains(wgpu::Backends::DX12) {
            eprintln!("GPU 시작: Dx12 컴파일러 설정 = {compiler}");
        }
        let backends = descriptor.backends;
        // 인스턴스 생성부터 디바이스 요청까지 다른 스레드의 생성·해제와 겹치지 않게 한다.
        let _lifecycle = lifecycle_lock();
        let instance = shared_instance(format!("{backends:?}/{compiler}"), &descriptor);
        let adapters = startup_step("어댑터 열거", || instance.enumerate_adapters(backends));
        if adapters.is_empty() {
            return Err(GpuError::NoAdapter);
        }

        // 하드웨어를 우선한다. 같은 물리 장치가 여러 백엔드로 중복 노출되므로,
        // 종류를 기준으로 고르는 것이 백엔드 이름으로 고르는 것보다 안전하다.
        let index = adapters
            .iter()
            .position(|a| {
                matches!(
                    a.get_info().device_type,
                    wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
                )
            })
            .unwrap_or(0);
        let adapter = adapters
            .into_iter()
            .nth(index)
            .expect("비어 있지 않음을 위에서 확인했다");

        let info = adapter.get_info();
        eprintln!(
            "GPU 시작: 선택 어댑터 = {} / {:?} / driver={} {}",
            info.name, info.backend, info.driver, info.driver_info
        );
        let class = match info.device_type {
            wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu => {
                AdapterClass::Hardware
            }
            // Cpu, Other, VirtualGpu는 모두 성능 측정에 쓸 수 없다고 본다.
            // VirtualGpu는 가상화 계층을 거치므로 수치를 신뢰할 수 없다.
            _ => AdapterClass::Software,
        };

        let (device, queue) = startup_step("디바이스 요청", || {
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("photo-gpu device"),
                ..Default::default()
            }))
        })
        .map_err(|e| GpuError::DeviceUnavailable(e.to_string()))?;

        let limits = device.limits();

        Ok(Self {
            instance: ManuallyDrop::new(instance),
            adapter: ManuallyDrop::new(adapter),
            device: ManuallyDrop::new(device),
            queue: ManuallyDrop::new(queue),
            adapter_name: info.name,
            driver: format!("{} {}", info.driver, info.driver_info),
            compiler,
            backend: info.backend,
            class,
            limits,
            released: false,
        })
    }

    /// wgpu 디바이스.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// wgpu 큐.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// 큐를 미리 깨워 첫 업로드의 일회성 비용을 지금 치른다.
    ///
    /// 첫 `write_texture`는 크기와 **무관하게** 약 34ms를 더 쓴다(GTX 1070 / Vulkan).
    /// 스테이징 경로와 드라이버 큐를 처음 준비하는 비용이다. 64x64를 올려도
    /// 2048x2048을 올려도 같은 34ms가 들고, 그 뒤로는 사라진다 — 같은 크기의
    /// 두 번째 타일이 36.9ms에서 3.6ms로 떨어지는 것으로 확인했다.
    ///
    /// 이 비용은 없앨 수 없지만 **옮길 수는 있다.** 프로그램이 시작할 때 한 번
    /// 불러 두면 사용자가 첫 사진을 열 때 기다리지 않는다. 90MB 프레임의 업로드가
    /// 43.8ms에서 10.3ms로 줄어든 것이 그 차이다.
    ///
    /// 한 번 넘게 불러도 해롭지 않다. 두 번째부터는 64x64 업로드 비용뿐이다.
    pub fn warm_up(&self) {
        const DIM: u32 = 64;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("queue warm-up"),
            size: wgpu::Extent3d {
                width: DIM,
                height: DIM,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let zeros = [0u8; (DIM * DIM * 2) as usize];
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &zeros,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(DIM * 2),
                rows_per_image: Some(DIM),
            },
            wgpu::Extent3d {
                width: DIM,
                height: DIM,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([]);
        // 준비가 실제로 끝날 때까지 기다린다. 기다리지 않으면 비용이 첫 업로드로
        // 다시 넘어가 옮긴 의미가 없어진다. 실패해도 워밍업은 최적화일 뿐이므로
        // 무시한다.
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }

    /// wgpu 인스턴스.
    ///
    /// 서피스는 인스턴스에서 만들어야 이 컨텍스트의 어댑터·디바이스와 호환된다.
    /// 다른 인스턴스로 만든 서피스는 설정 단계에서 거부된다.
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// wgpu 어댑터.
    ///
    /// `surface.get_capabilities(adapter)`로 지원 포맷과 표시 모드를 조회할 때 쓴다.
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// 어댑터 이름 (진단·리포트용).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// 사용 중인 그래픽 백엔드.
    ///
    /// 개발은 Vulkan, 출시는 D3D12로 갈리므로(ADR-0001) 측정 결과에 반드시 기록한다.
    pub fn backend(&self) -> wgpu::Backend {
        self.backend
    }

    /// 어댑터 종류. 성능 수치의 유효성 판단에 쓴다.
    pub fn class(&self) -> AdapterClass {
        self.class
    }

    /// 단일 텍스처의 최대 한 변 길이.
    ///
    /// 타일 크기를 정할 때 이 값을 넘지 않아야 한다. 소프트웨어 렌더러는 8192,
    /// 최신 GPU는 통상 16384 이상이다.
    pub fn max_texture_dimension(&self) -> u32 {
        self.limits.max_texture_dimension_2d
    }

    /// 단일 버퍼의 최대 크기 (바이트).
    pub fn max_buffer_size(&self) -> u64 {
        self.limits.max_buffer_size
    }

    /// 환경 요약 한 줄. 벤치마크 리포트 머리말에 그대로 쓸 수 있다.
    pub fn summary(&self) -> String {
        format!(
            "{} / {:?} / {:?} / max_texture={} / max_buffer={}MB",
            self.adapter_name,
            self.backend,
            self.class,
            self.max_texture_dimension(),
            self.max_buffer_size() / 1_048_576
        )
    }

    /// 실제 백엔드와 함께 기록할 드라이버·Dx12 컴파일러 정보다.
    pub fn startup_details(&self) -> String {
        format!(
            "driver={} / dx12_compiler={}",
            self.driver,
            if self.backend == wgpu::Backend::Dx12 {
                &self.compiler
            } else {
                "해당 없음"
            }
        )
    }

    /// 테스트에서 쓸 컨텍스트를 만든다. 어댑터가 없으면 `None`이다.
    ///
    /// ## 왜 이 함수가 라이브러리에 있는가
    ///
    /// "어댑터가 없으면 테스트를 건너뛴다"는 정책은 편리하지만 위험하다. **건너뛴
    /// 테스트도 `ok`로 보고되므로, 셰이더가 한 번도 실행되지 않았는데 CI가 초록색인
    /// 상태**를 만들 수 있다. 실제로 Windows 러너에서 D3D12 경로가 검증되고 있는지
    /// CI 로그만으로는 확인할 수 없었다 — 통과와 건너뜀이 똑같이 보였기 때문이다.
    ///
    /// 그래서 `PHOTO_REQUIRE_GPU`가 설정된 환경에서는 어댑터 부재를 **실패로 바꾼다.**
    /// 드라이버를 설치한 CI 잡에 이 변수를 주면, 그 잡의 초록색이 "건너뛰었다"가 아니라
    /// "실행했고 통과했다"를 뜻하게 된다.
    ///
    /// 여러 테스트가 공유하므로 정책을 한곳에 두었다. 테스트마다 따로 판단하면 한 곳만
    /// 빠뜨려도 같은 구멍이 다시 생긴다.
    pub fn for_tests() -> Option<Self> {
        match Self::new() {
            Ok(ctx) => {
                // `--nocapture`로 실행하면 CI 로그에 어떤 어댑터가 잡혔는지 남는다.
                eprintln!("GPU 환경: {}", ctx.summary());
                Some(ctx)
            }
            Err(GpuError::NoAdapter) => {
                if std::env::var_os(REQUIRE_GPU_ENV).is_some() {
                    panic!(
                        "{REQUIRE_GPU_ENV}가 설정되었으나 GPU 어댑터를 찾을 수 없습니다. \
                         드라이버가 설치된 환경에서만 이 변수를 설정하세요."
                    );
                }
                eprintln!("건너뜀: GPU 어댑터가 없는 환경");
                None
            }
            Err(e) => panic!("컨텍스트 생성 실패: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 컨텍스트를 만들 수 있으면 요약 정보가 나와야 한다.
    ///
    /// 어댑터가 아예 없는 환경(일부 CI 러너)에서는 건너뛴다. 여기서 실패시키면
    /// "테스트가 빨간 것이 정상"인 상태가 만들어져 신호가 죽는다.
    #[test]
    fn context_reports_environment() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };

        assert!(!ctx.adapter_name().is_empty());
        assert!(ctx.max_texture_dimension() >= 2048, "최소한의 텍스처 크기");
        assert!(!ctx.summary().is_empty());
        // CI가 명시한 단일 백엔드가 실제로 선택됐는지 확인한다.
        match std::env::var("WGPU_BACKEND").as_deref() {
            Ok("dx12") => assert_eq!(ctx.backend(), wgpu::Backend::Dx12),
            Ok("vulkan") => assert_eq!(ctx.backend(), wgpu::Backend::Vulkan),
            _ => {}
        }
    }

    /// `release_with`는 의존 자원을 수명 락을 잡은 채 놓고, 남은 복제본은 계속 쓸 수 있다.
    #[test]
    fn release_with_drops_dependents_inside_lifecycle_lock() {
        /// 해제되는 순간 수명 락이 잡혀 있었는지 기록한다.
        struct Probe(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Probe {
            /// 같은 스레드가 락을 쥐고 있으면 `try_lock`은 실패한다.
            fn drop(&mut self) {
                self.0.store(
                    DEVICE_LIFECYCLE.try_lock().is_err(),
                    std::sync::atomic::Ordering::SeqCst,
                );
            }
        }
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("release_with 검사"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let locked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let survivor = ctx.clone();
        ctx.release_with((texture, Probe(locked.clone())));
        assert!(
            locked.load(std::sync::atomic::Ordering::SeqCst),
            "의존 자원은 수명 락 안에서 놓여야 한다"
        );
        assert!(
            DEVICE_LIFECYCLE.try_lock().is_ok(),
            "호출 뒤에는 락이 풀린다"
        );
        // 복제본의 디바이스는 여전히 유효하다.
        survivor.queue().submit(std::iter::empty());
        survivor
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .unwrap();
    }

    /// 소프트웨어 어댑터에서는 성능 측정이 무효로 표시되어야 한다.
    #[test]
    fn software_adapter_invalidates_performance() {
        assert!(!AdapterClass::Software.is_performance_valid());
        assert!(AdapterClass::Hardware.is_performance_valid());
    }
}
