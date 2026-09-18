# XMP 선택 보존 범위 상태 확인 — Linux 검증

2026-09-18 · 로드맵73 · [ADR0082](../adr/ADR-0082-XMP-선택-보존-범위-상태-확인.md) ·
[Windows 안내](../guides/xmp-scope-check.md). CI/대체 러너 미실행.

## 결과

| 검사 | 결과 | 명령 경과 |
|---|---|---:|
| Studio 기본 `cargo test -p studio xmp` | 76 통과·6 ignored | 6.69초 |
| Studio LibRaw `cargo test -p studio --features libraw xmp` | 80 통과·8 ignored | 11.77초 |
| `cargo test -p photo-catalog` | 94 통과·2 ignored | 2.06초 |
| 관련 두 패키지 모든 타깃 clippy 기본/LibRaw | 경고 없음 | 3.00/3.19초 |
| fmt / diff 공백 검사 | 통과 | 별도 미측정 |
| Vulkan 강제 `capture_incremental_xmp` | 1 통과·12화면 | 23.17초 |

기본/LibRaw 검사는 빌드 포함이다. 초기 제품 코드 no-run 빌드8.29초도 성공했다.
표식 자체의 비용은72의 5만 행 측정을 재사용하며 이번에는 성능 수치를 새로 주장하지 않는다.

신규 회귀는 실제 writer의 대상 창/요청 번호 왕복과 읽기만/외부 커밋, 두 창의
800×600·배율1/1.5/2 포인터 클릭·선택/커서 보존, 실패 뒤 성공 시점 보존,
중복·취소·적용·새 검토/카탈로그 수명 뒤 늦은 응답 폐기를 검사한다.
기존 XMP 검사는 정본/파일 충돌·실패·재시작·적용 회귀를 포함한다.

화면은 GTX1070/Vulkan/Hardware에서12개를 생성하고 재구축 결과800×600·배율2의
범위 확인/기존 재탐색 버튼과 행 영역을 육안 확인했다. Windows/NTFS/Dx12 실기는 미실행이다.

![범위 상태 확인 버튼](../images/xmp-scope-check/xmp-rebuild-result-800x600-2.png)

## 범위와 재현

```sh
cargo clippy -p studio -p photo-catalog --all-targets -- -D warnings
cargo clippy -p studio -p photo-catalog --all-targets --features studio/libraw -- -D warnings
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_DIR=/tmp/roadmap73-screens cargo test -p studio --features libraw capture_incremental_xmp -- --ignored --nocapture
```

COUNT/파일 읽기·DB 스키마/저장/복구 알고리즘·GPU/RAW 계산·빌드 설정은 변경하지 않았다.
전체 workspace/wasm/별도 대형 RAW 코퍼스·제품 release 빌드는 영향 범위 밖이므로 생략했다.
원시 로그와12화면은 `target/task-timing/roadmap73/`에 보관한다.
표식은 범위 밖 쓰기도 관찰하며 외부 XMP만의 변경은 감지하지 않는다.
확인 취소는 이미 큐에 보낸 명령을 강제 중단하지 않고 결과만 폐기한다.
