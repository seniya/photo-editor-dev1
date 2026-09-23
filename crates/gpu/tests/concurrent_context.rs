//! 여러 스레드가 동시에 GPU 컨텍스트를 만들고 해제해도 프로세스가 죽지 않는지 검증한다.
//!
//! ## 배경
//!
//! 2026-09-20 studio 기본 병렬 검사의 SIGSEGV 코어 덤프에서, 한 스레드가
//! `vkCreateInstance` 안에서 NVIDIA ICD를 `dlopen`하는 동안 다른 스레드의
//! `vkEnumerateInstanceExtensionProperties`가 null 함수 포인터를 호출해 죽은 스택을
//! 확인했다(Vulkan 로더 1.3.275, 드라이버 535). cargo 테스트 하네스는 검사마다 스레드를
//! 쓰므로 컨텍스트 생성이 겹칠 수 있다. [`GpuContext`]는 인스턴스 생성·해제를 프로세스
//! 전역에서 직렬화하며, 이 검사는 그 경합을 일부러 크게 만들어 회귀를 잡는다.

use std::sync::{Arc, Barrier};

use photo_gpu::GpuContext;

/// 동시에 컨텍스트를 만드는 스레드 수.
const THREADS: usize = 8;
/// 동시 생성·해제를 반복하는 횟수.
const ROUNDS: usize = 6;

/// 장벽으로 출발을 맞춘 여러 스레드가 컨텍스트 생성·간단한 제출·해제를 반복한다.
#[test]
fn concurrent_context_creation_and_drop_do_not_crash() {
    // 어댑터가 없는 환경이면 건너뛴다(PHOTO_REQUIRE_GPU가 있으면 실패).
    let Some(probe) = GpuContext::for_tests() else {
        return;
    };
    drop(probe);

    for _ in 0..ROUNDS {
        let barrier = Arc::new(Barrier::new(THREADS));
        let workers: Vec<_> = (0..THREADS)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let ctx =
                        GpuContext::new().expect("첫 생성에 성공한 환경에서는 계속 성공해야 한다");
                    // 실제로 쓸 수 있는 디바이스인지 빈 제출 한 번으로 확인한다.
                    ctx.queue().submit(std::iter::empty());
                    ctx.device()
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: None,
                        })
                        .expect("빈 제출은 완료되어야 한다");
                    // 해제도 동시에 일어나도록 다시 맞춘다.
                    barrier.wait();
                    drop(ctx);
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("작업 스레드가 패닉 없이 끝나야 한다");
        }
    }
}

/// 기존 디바이스에서 할당·파이프라인 생성이 계속되는 동안 새 컨텍스트를 반복해 만든다.
///
/// 2026-09-23 studio LibRaw 검사 교착 코어: 새 인스턴스 생성과 기존 디바이스 작업이 NVIDIA
/// 드라이버 내부 뮤텍스를 반대 순서로 잡았다. 인스턴스를 프로세스에서 공유한 뒤에는 새
/// 컨텍스트가 디바이스만 만든다. 이 합성 부하는 공유 전 코드에서도 교착을 재현하지 못했다
/// (8회 0건). 공유 인스턴스 경로에서 동시 사용이 멈추지 않는지만 지킨다.
#[test]
fn new_contexts_while_existing_devices_work_do_not_deadlock() {
    let Some(busy) = GpuContext::for_tests() else {
        return;
    };
    let busy = Arc::new(busy);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let workers: Vec<_> = (0..3)
        .map(|i| {
            let (busy, stop) = (Arc::clone(&busy), Arc::clone(&stop));
            std::thread::spawn(move || {
                let module = busy
                    .device()
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: None,
                        source: wgpu::ShaderSource::Wgsl(
                            "@compute @workgroup_size(1) fn main() {}".into(),
                        ),
                    });
                let mut n = 0u32;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _texture = busy.device().create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: wgpu::Extent3d {
                            width: 1024 + i * 64 + n % 7,
                            height: 1024,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba32Float,
                        usage: wgpu::TextureUsages::STORAGE_BINDING,
                        view_formats: &[],
                    });
                    let _pipeline =
                        busy.device()
                            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                                label: None,
                                layout: None,
                                module: &module,
                                entry_point: Some("main"),
                                compilation_options: Default::default(),
                                cache: None,
                            });
                    n += 1;
                }
            })
        })
        .collect();
    for _ in 0..12 {
        let ctx = GpuContext::new().expect("새 컨텍스트");
        ctx.queue().submit(std::iter::empty());
        drop(ctx);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for worker in workers {
        worker.join().expect("작업 스레드가 패닉 없이 끝나야 한다");
    }
}
