# 백그라운드 센서 썸네일·동시 GPU 검증

> 2026-09-05 · Linux Mint / GTX 1070 / Vulkan / Hardware / Rust release
> [ADR-0019](../adr/ADR-0019-백그라운드-GPU-썸네일과-전체-준비.md)

## 실제 자료와 측정 범위

Sony A1 50.1MP를 **4330×2892**로 계속 현상하면서 작업 스레드가 복사한 Canon R5 II CR3와
Hasselblad CFV-50c 3FR의 256px 센서 썸네일을 차례로 만든다. 두 논리 디바이스 모두 GTX 1070 /
Vulkan을 선택했다. 원본 코퍼스에 쓰지 않고 임시 카탈로그·복사본·캐시를 사용한다.
썸네일 결과와 디스크 재열기 픽셀이 일치하고 정상 종료 응답 후 자원이 해제되는지 검사한다.

최종 도구 실행의 표본:

| 항목 | 값 |
|---|---:|
| Canon 백그라운드 완료 | 667.771ms |
| Hasselblad 백그라운드 완료 | 963.872ms |
| 동시에 진행한 현재 사진 현상 | 122회 |
| 현재 사진 현상 p95 / 최대 | 15.422ms / 34.028ms |
| 자식 프로세스 최대 RSS | 1210.99MiB |
| 해당 테스트 PID의 관측 GPU 메모리 최대 | 288MiB |
| GPU 표본 수 | 24 |

이전 같은 시나리오 실행은 RSS 745.48MiB, 관측 GPU 190MiB, 현상 p95 15.584ms였다.
실행 간 차이가 있어 낮은 값만 채택하지 않았다. 높은 RSS 표본도 초기 2GiB 예산 안이지만
앱 전체/모든 전환 경로의 메모리 보장을 뜻하지 않는다.

RSS는 Linux RUSAGE_CHILDREN의 최대값이며 테스트와 작은 nvidia-smi 자식 프로세스를 포함한다.
GPU는 nvidia-smi 호출 시간 + 100ms 간격의 **관측 최대, 실제 피크의 하한**이다. 순간 할당을
놓칠 수 있으므로 이것만으로 1GiB GPU 상한 통과를 선언하지 않는다. 다른 프로세스의 GPU 메모리는 제외한다.

현상 p95는 GPU 완료 대기까지이며 실제 창의 입력·egui 합성·present·전체 프레임 p95가 아니다.
최대 34.028ms가 관측되었다. F2/F8/F9 Windows 판정은 계속 미완료다.

## 재현

Windows 진단 테스트(실제 창 조작과 별도):

```powershell
$env:PHOTO_REQUIRE_GPU = "1"
$env:WGPU_BACKEND = "dx12"
cargo test -p studio --release --features libraw background_sensor_thumbnail_while_developing -- --nocapture
```

코퍼스가 없으면 해당 실제 파일 테스트는 건너뛴다. 코퍼스 없는 동시 디바이스 테스트는
`synthetic_background_gpu_matches_foreground`이며 Linux 소프트웨어 Vulkan에서 통과했다.
두 GPU CI 잡에도 해당 테스트를 추가했고 `375873f`의 [CI 8잡](https://github.com/seniya/photo-editor-dev1/actions/runs/33971473546)이 모두 통과했다. Windows 실제 창 절차는 [RUN §10](../guides/run-studio.md#10-03-d-백그라운드-전체-썸네일-준비)이다.

Linux/NVIDIA 개발 진단 도구:

```bash
cargo test -p studio --release --features libraw --no-run --message-format=json > /tmp/studio-tests.jsonl
python3 scripts/profile-studio-background.py /tmp/studio-tests.jsonl
```

도구는 선택한 테스트 PID만 추적하며 실패/중단 때 자신이 시작한 테스트를 정리한다.

## 기능·종료 검사

100 ID 페이지 상한·최신 편집 재읽기·준비 시작 전 취소·실패 집계·원본 행 보존을 검사했다.
캐시 오류는 전체 준비만 중지하고 가시 사진의 기존 RAW 경로를 유지한다.

기본 구성 GPU surface 테스트가 4개 검사 성공 뒤 SIGSEGV로 종료한 한 사례를 기록했다.
GDB에서는 재현하지 못했다. 테스트 컨텍스트를 검사 종료 때 해제하도록 수명을 보완하고
별도 프로세스 10회 정상 종료를 확인했다. native 원인 스택은 확보하지 못했으며 재발 시
동일 시점의 드라이버/스택을 확인한다. 완료 코드까지 정상이어야 전체 검사 통과로 처리한다.
