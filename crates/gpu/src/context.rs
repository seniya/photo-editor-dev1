//! 헤드리스 GPU 컨텍스트.
//!
//! 창(surface) 없이 GPU를 쓴다. 계산 결과를 화면에 그리는 대신 메모리로 읽어오므로,
//! 디스플레이가 없는 환경이나 SSH 세션에서도 파이프라인을 실행하고 검증할 수 있다.
//! 이 선택의 배경은 ADR-0005에 있다.

use std::fmt;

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
            Self::NoAdapter => f.write_str("사용 가능한 GPU 어댑터가 없습니다"),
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
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    backend: wgpu::Backend,
    class: AdapterClass,
    limits: wgpu::Limits,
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
    /// 사용 가능한 어댑터로 헤드리스 컨텍스트를 만든다.
    ///
    /// 하드웨어 GPU를 우선하고, 없으면 소프트웨어 렌더러로 되돌아간다. 되돌아간
    /// 경우 [`Self::class`]가 [`AdapterClass::Software`]가 되므로 호출 측이 성능
    /// 수치의 유효성을 판단할 수 있다.
    pub fn new() -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapters = instance.enumerate_adapters(wgpu::Backends::all());
        if adapters.is_empty() {
            return Err(GpuError::NoAdapter);
        }

        // 하드웨어를 우선한다. 같은 물리 장치가 여러 백엔드로 중복 노출되므로,
        // 종류를 기준으로 고르는 것이 백엔드 이름으로 고르는 것보다 안전하다.
        let adapter = adapters
            .iter()
            .find(|a| {
                matches!(
                    a.get_info().device_type,
                    wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
                )
            })
            .or_else(|| adapters.first())
            .expect("비어 있지 않음을 위에서 확인했다");

        let info = adapter.get_info();
        let class = match info.device_type {
            wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu => {
                AdapterClass::Hardware
            }
            // Cpu, Other, VirtualGpu는 모두 성능 측정에 쓸 수 없다고 본다.
            // VirtualGpu는 가상화 계층을 거치므로 수치를 신뢰할 수 없다.
            _ => AdapterClass::Software,
        };

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("photo-gpu device"),
            ..Default::default()
        }))
        .map_err(|e| GpuError::DeviceUnavailable(e.to_string()))?;

        let limits = device.limits();

        Ok(Self {
            device,
            queue,
            adapter_name: info.name,
            backend: info.backend,
            class,
            limits,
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
        let ctx = match GpuContext::new() {
            Ok(c) => c,
            Err(GpuError::NoAdapter) => {
                eprintln!("건너뜀: GPU 어댑터가 없는 환경");
                return;
            }
            Err(e) => panic!("컨텍스트 생성 실패: {e}"),
        };

        assert!(!ctx.adapter_name().is_empty());
        assert!(ctx.max_texture_dimension() >= 2048, "최소한의 텍스처 크기");
        assert!(!ctx.summary().is_empty());
        eprintln!("GPU 환경: {}", ctx.summary());
    }

    /// 소프트웨어 어댑터에서는 성능 측정이 무효로 표시되어야 한다.
    #[test]
    fn software_adapter_invalidates_performance() {
        assert!(!AdapterClass::Software.is_performance_valid());
        assert!(AdapterClass::Hardware.is_performance_valid());
    }
}
