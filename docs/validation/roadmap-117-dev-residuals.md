# 로드맵117 — 오너 입력 없이 진행한 잔여 개발의 Linux 검증

2026-09-23 · Linux Mint 22.3 / GTX 1070 / Vulkan / NVIDIA 535.309.01 · 계획 [117](../roadmaps/roadmap_117.md)
원시 로그: `target/task-timing/r117/`(저장소 밖 산출물). CI·대체 runner 실행 없음. Windows 판정 없음.

## A1 손실 압축 DNG

| 항목 | 결과 |
|---|---|
| libjpeg-turbo 3.1.2 정적 빌드(`build-libjpeg.sh`) | 통과, 5.20s, SIMD 없음·PIC·공유 라이브러리 없음 |
| LibRaw 재빌드 검증기 | `capabilities=0x000000d0`, zlib/jpeg/x3f on, 금지 컴포넌트 없음 |
| `Adobe_5D3_lossy.DNG` 해독(release `develop`) | 5760×3840, 4채널(유효 3), 해독 402.6ms, 1152×768 PNG 현상 |
| `Adobe_5D3_lossless.DNG` 대조 | CFA 5796×3870 유효 영역, 같은 장면으로 현상(육안 대조) |
| raw 코퍼스 회귀 19개 | 통과(신규 `lossy_dng_decodes_when_libjpeg_is_linked` 포함) |

두 PNG의 밝기·색은 조금 다르다. 손실판은 변환기가 이미 선형화·기본 자르기를 적용한 색 분리
데이터라 같은 파이프라인 단계를 타지 않는다. 화질 판정이나 v1 지원 확대가 아니다.
libjpeg가 없는 빌드의 거부 경로는 이 머신에서 실행하지 않았다(검사 코드만 있음).

## A2 병렬 SIGSEGV와 교착

- 원인 스택: systemd-coredump의 2026-09-20 13:25 `studio-c40d5b619a8e1224` 코어. 크래시 스레드
  `vkEnumerateInstanceExtensionProperties`→주소 0 호출, 동시에 다른 스레드가 `vkCreateInstance`에서
  `libGLX_nvidia`의 `vk_icdNegotiateLoaderICDInterfaceVersion`→`dlopen` 진행 중.
- 재현 검사 `crates/gpu/tests/concurrent_context.rs`(8스레드×6회 동시 생성·제출·해제):
  수정 전 19회째에 교착(SIGABRT로 코어 확보, `vkDestroyDevice`의 드라이버 스레드 join과
  `vkDestroyInstance` 로더 뮤텍스 대기). 수정 후 **30/30 통과, 148초**(회당 60초 제한).
- 수정 전 표본은 19회에서 멈췄고, 재빌드가 같은 경로의 실행 파일을 바꿨으므로 그 뒤의 실행은 버렸다.

## A3 노이즈 감소 현상 비용

합성 20MP 베이어 5472×3648, 1/5 미리보기(작업 영역 32개), NR `[0.4,0.3,0.6]`, release,
`detail_stage_cost_probe` 각 12회(nearest-rank).

| 모드 | 이전 p50/p95 ms | 이후 p50/p95 ms |
|---|---:|---:|
| 전체 재계산 | 109.260 / 122.569 | 74.331 / 81.401 |
| 노이즈만 변경 | 22.240 / 81.775 | 13.653 / 61.420 |
| 톤만 변경 | 4.291 / 22.228 | 1.761 / 14.327 |
| NR 끔 | 3.445 / 3.629 | 3.428 / 3.796 |

중간 시도(대기 항목을 캐시 밖 묶음에 둠)는 전체 73.6ms였으나 노이즈 변경 72.1ms로 **악화**되어
기각했다. 실제 사진(`source_roundtrip_probe`, 목표 폭 1000px, 같은 NR, release, 첫 회 제외):

| 표본 | 이전(2026-09-20) warm develop p50/p95 ms | 이후 p50/p95 ms | 회수 |
|---|---:|---:|---:|
| Sony α7 IV 오너 표본 | 45.806 / 47.320 | 26.864 / 28.065 | 228 |
| DJI FC6310 DNG | 171.570 / 173.922 | 135.182 / 136.217 | 228 |

매 회 사진별 GPU 픽셀 SHA 기준 일치, 측정 프로세스 마지막 VmRSS 500,496KiB. 16ms 목표는 여전히 미달이다.
GPU 기본 테스트 57개(legacy 픽셀 동일성·분할/취소/재개·새 대기 횟수 검사 포함) 통과,
의존성 캐시 검사 재계산 p50 2.517ms/재사용 0.204ms·디스패치 `[1,1,1,25]` 유지.

## A4 자원 회계

- 종류별 원장 단위 검사, 메모리 관측 3개, JPEG 예약 상한 검사(곱셈 넘침을 검사가 발견해 포화 연산으로 수정).
- 실측 관측 한 줄(검사 프로세스): `rss=352018432 ... ui_texture 4096 ... gpu_allocator[unreported]`.
  wgpu 27 Vulkan은 할당기 보고가 없다.
- 첫 전체 LibRaw 실행에서 source_worker 타임아웃 2건. JPEG 해독 예약이 FIFO에서 768MiB 센서 해독
  뒤에 줄을 서는 구조가 원인 후보였고, 앱에서도 썸네일 지연이 되므로 작은 요청 차선(64MiB/128MiB)을
  추가했다. 첫 차선 설계(앞선 대기 합계를 남김)는 막힌 맨 앞 요청이 있을 때 한 번도 성립하지 않아
  검사 작성 중 기각했다.
- 같은 실행의 source_cache 거절 1건은 병렬 검사들이 전역 1GiB 논리 예산을 나눠 쓴 격리 실패였다
  (코퍼스 15종으로 증가). 검사 빌드에서만 전역 한도를 8배로 두었다.

## A5 래스터 마스크 저장 기반

core 코덱 4개(왕복·결정성·경계 길이·손상/비정규 거부·쌍선형), catalog 저장소 6개(내용 주소·재열기,
손상 거부·Quick/Full 무결성, 정리, v7→v8 이행·백업, 백업 포함) 통과. 기존 이행 검사의 버전 기대값
7→8을 갱신했다. 편집 명세·GPU·UI 연결은 없다.

## 전체 검증

| 명령 | 결과 |
|---|---|
| `cargo fmt --all -- --check` | 통과 |
| clippy 기본 / LibRaw(`--all-targets -D warnings`) | 통과 / 통과(첫 실행의 검사 코드 경고 2건 수정 후) |
| core `wasm32-unknown-unknown` 빌드 | 통과 |
| 기본 워크스페이스(실제 Vulkan 필수) | 857 통과 · 0 실패 |
| LibRaw 워크스페이스(실제 Vulkan 필수) | 첫 실행 920/7 실패 → 수정 후 연속 2회 928 통과 · 0 실패(62.80s, 59.30s) |

첫 LibRaw 실패 7건: 코퍼스 수 기대값 2, 촬영정보 오프셋 기대값 2(Adobe DNG), 병렬 예산 3.
실패를 없었던 일로 처리하지 않고 위 원인과 함께 남긴다.
