# 로드맵 05 베타 준비 검증

2026-09-06 · Linux 개발 검증 완료. Windows 실기와 ZIP 생성은 오너 PC 대기다.
[설계 결정](../adr/ADR-0029-베타-진단과-로컬-패키징.md), [Windows 절차](../guides/beta-guide.md).

## 범위

버전/고지·진단 저장 실패/충돌·부분 성공/취소 기록, egui 포커스와 키 반복·빈 화면·
최소 창, PowerShell 패키징 입력/누락/소스 체크섬을 확인한다. 반복 실제 RAW는
DJI_FC6310.DNG 한 장의 노출·WB 저장→JPEG 출력→Worker 종료→DB/XMP 재열기를
8회 수행한다. 각 회 JPEG 디코딩/치수·원본 바이트 보존과 마지막 보정을 대조한다.

RSS 기준은 측정 전 ADR-0029에 정했다. 반복 후 1GiB 미만, 2→8회 증가 128MiB 미만이며
별도 프로세스 전체 최대 RSS와 GPU 관측 피크를 함께 남긴다. GPU 관측 피크는 샘플링
하한이다. 8회의 짧은 실제 RAW 표본은 장시간 누수 부재나 전체 UI 성능을 증명하지 않는다.

## 실행 결과

환경: Linux x86_64, NVIDIA GTX 1070, 드라이버 535.309.01, Vulkan. 기존 빌드 캐시·
로컬 코퍼스를 사용했다. 검사 소스는 `69b7ea0` 위의 로드맵 05 작업 트리이며 기능 커밋은 `f8c1054`다.

| 검사 | 결과 | 명령 벽시계 |
|---|---|---|
| 전체 workspace LibRaw·실제 Vulkan | 392개 통과 (studio 64개, 명시 성능 2개 제외) | 42.83초 |
| 전체 workspace 기본 피처 | 337개 통과 | 7.42초 |
| clippy 전체 타깃 LibRaw / 기본 | 둘 다 통과 | 1.00 / 1.04초 |
| fmt / core wasm32 | 통과 | 0.30 / 0.40초 |
| studio release 테스트 빌드 / 실행본 빌드 | 통과 | 19.04 / 19.44초 |
| PowerShell 7 Linux 문법·패키지 입력 검사 | 정상, 한글 경로, 고지/실행본 누락, MZ 불일치, 소스 SHA 불일치 검사 통과 | 최종 0.49초 |
| release `studio --version` | 창/GPU 없이 커밋·Linux x64·LibRaw 표시 확인 | 별도 미측정 |
| 실제 RAW 8회 반복 | 8회 모두 저장/출력/재시작·원본 보존 통과 | 하네스 5.04초, 관측 포함 5.061초 |

8회의 작업 시간은 1021.242, 552.373, 707.568, 537.712, 534.012, 532.891,
532.917, 533.304ms였다. 8개 표본 nearest-rank p95는 1021.242ms(최댓값)이며
처음 초기화 비용을 포함한다. 첫 사진 화면 표시나 입력 지연의 p95는 아니다.

반복 종료 후 RSS는 117.50→143.61→148.46→148.63→148.66→148.68→148.73→148.73MiB.
2→8회 증가 **5.12MiB**로 기준 128MiB 미만, 모두 1GiB 미만이다. 프로세스 전체
최대 RSS는 **526.66MiB**, GPU 관측 최대는 **139MiB**(28개 유효 표본)였다.
100ms 휴식+nvidia-smi 실행 간격으로 GPU를 읽었으므로 순간 피크의 하한이다.
최대 RSS는 자식 프로세스 rusage(검사 및 작은 nvidia-smi 프로세스)를 사용한다.

재현 가능한 Linux 개발 명령:

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
cargo test --workspace
cargo clippy --workspace --all-targets --features studio/libraw,photo-raw/libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw export_tests::repeated_edit_export_restart_probe -- --exact --ignored --nocapture
```

PowerShell 입력 검사는 `scripts/tests/package-studio.tests.ps1`이다. 이 검사의 임시
MZ 바이트는 실행 가능한 Windows PE 전체를 증명하지 않는다. 실제 경로는 Windows에서
새 빌드 후 `--version` 실행·커밋 대조를 추가 수행한다.

실패 이력: 키 repeat의 egui 재계산에 맞춰 테스트를 수정했고 새 반복 검사의 저장
반환형 오류를 수정했다. clippy 중첩 조건도 정리했다. 통과 후 조건문의 동등한 문법
정리 때문에 전체 workspace를 반복하지 않았으며 최종 두 구성 정적 검사와 release
반복을 수행했다. [연구 기록](../research/research-agenda.md#21-로드맵-05-베타-준비의-범위와-보류-2026-09-06).

Windows/MSVC 빌드·ZIP 실행·표시/DPI·물리 입력은 Linux 테스트로 통과 처리하지
않는다. 기존 저장/출력 통합은 전체 검사에서 포함했고 신규 자원 표본은 별도다.
GitHub Actions 또는 대체 CI는 실행하지 않았다. 로그는 로컬 무시 경로
`target/task-timing/roadmap05/`, 시간/후속 작업은 [세션 기록](../state/20260906_134750.md)에 있다.

기능 커밋 push 후 기본 `cargo run -p studio -- --version`을 3.14초에 확인했다.
새 커밋 `f8c10548f852`와 `libraw=false`를 표시해 커밋 변경 추적도 통과했다.
이 검사는 새 Git 상태에 대한 빌드 메타데이터 검증이며 전체/성능 재실행이 아니다.
