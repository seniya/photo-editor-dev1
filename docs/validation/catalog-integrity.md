# 카탈로그 무결성 점검·제한 복구 보고서

> 2026-09-08 · Linux 개발 검증 · 구현 `5867203` + 완료 화면/하네스
> 결정: [ADR-0052](../adr/ADR-0052-읽기-전용-카탈로그-무결성-점검과-제한-보고서.md) ·
> 계획: [로드맵 25](../roadmaps/roadmap_25.md)

## 확인한 사용자 결과

라이브러리 **관리 · 복구 → 카탈로그 무결성 점검…**에서 전체 카탈로그 또는 현재 페이지 체크 사진을
고른다. 기본 SQLite `quick_check` 또는 명시적 전체 페이지 검사를 실행하고 application/schema version,
외래키와 photos/locations/edits/selections/xmp_sync 필수 1:1 행을 확인한다. 이 결과와 RAW·XMP·캐시·
부속 파일 검사는 DB와 파일을 수정하지 않는다.

RAW는 온라인, 누락, stamp 변경, 저장 해시 없음, 읽기 실패로 집계한다. XMP는 로드맵 24와 같은 제한
판독으로 최신, 누락, 대기, 충돌, 손상을 구분한다. 썸네일/프리뷰 SQLite는 정본과 다른 application ID,
페이지·행 범위·이미지 체크섬을 읽고, workspace·사용자 정의·일괄 이력은 기존 형식/상한/카탈로그 결합
계약으로 검사한다. 캐시·선택 부속 문제는 카탈로그 정본 손상과 구분한다.

복구는 자동 실행하지 않는다. 결과에 DB 백업 복원→원본 연결/루트 재연결→충돌·손상 XMP 검토→누락·
대기 XMP 재구축→캐시 재생성/부속 원문 확인 순서를 표시하고 기존 복구 화면으로 이동한다.

JSON/텍스트 보고서는 1MiB, 비정상 상세 1,000건, 상세 512자 상한이며 사진 안정 ID와 집계만 담는다.
경로·파일명·XMP 원문·사진 픽셀을 넣지 않고 자동 전송하지 않는다. 새 파일로만 저장하며 JSON payload
SHA-256, 형식 버전, 사진 수와 현재 정본 범위 토큰을 다시 확인한다. 후속 writer가 DB를 바꾸면 오래된
보고서로 표시하고 재점검을 요구한다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 카탈로그/캐시 관련 | quick/full, schema/application, 외래키·필수 행, 정본 범위 토큰 변경, 캐시 없음/형식/체크섬 손상 4개 통과 |
| Studio 관련 | RAW/XMP/부속 분류, 취소, 경고 ID 재검사, JSON/text 새 파일·상한·변조·후속 변경, worker 왕복, 최소 창 세 DPI 5개 통과 · 1만 검사 1개 명시 제외 |
| 기본 workspace | 499개 통과, 6개 명시 성능/화면 검사 제외 · 12.62초 |
| LibRaw/Vulkan workspace | 564개 통과, 12개 명시 성능/화면 검사 제외 · 54.16초 |
| 정적/플랫폼 | 기본 clippy 2.96초, LibRaw clippy 3.13초, fmt 0.52초, wasm32 0.12초, LibRaw Studio release 35.83초 통과 |

GitHub Actions Linux/Windows는 실행하지 않았다. 주요 Linux 명령은 다음과 같다.

```bash
cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan \
  cargo test --workspace --features studio/libraw,photo-raw/libraw
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets \
  --features studio/libraw,photo-raw/libraw -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
```

## 1만 사진 release 표본

작은 합성 RAW 파일 1만 개 생성·등록 14.313초는 기능 비용과 분리했다. 준비된 release 실행의 읽기 전용
무결성 점검은 0.826초였고 비정상 전체 1만 건을 집계하면서 상세 1,000건, 생략 9,000건으로 제한했다.
전체 하네스는 15.51초, 최대 RSS 88,144KiB(약 86.1MiB)였다.

최초 release 빌드를 포함한 명령은 1분 11.25초·최대 RSS 1,489,308KiB였으며 기능 상주 메모리로 사용하지
않는다. 작은 파일/NVMe 결과는 대형 RAW 총 바이트, 복잡한 XMP·큰 캐시, HDD/외장 장치와 Windows NTFS
성능을 대표하지 않는다.

## 실제 RAW·화면

DJI FC6310 DNG 복사본을 등록하고 전체 SHA-256을 저장한 뒤 full DB/RAW/XMP/부속 점검을 실행했다.
점검 전후 RAW SHA-256과 DB 범위 토큰이 같았고 RAW는 온라인으로 집계됐다. 준비된 LibRaw 검사 전체는
2.78초·최대 RSS 85,836KiB(약 83.8MiB)였다. 이 기능은 RAW 픽셀을 현상하지 않으며 전체 LibRaw/Vulkan
workspace가 기존 GPU 결과 불변을 별도로 확인한다.

GTX 1070/Vulkan과 실제 DJI 배경에서 결과 모달을 1440×900 100%, 800×600 100/150/200%로 렌더했다.
200% 최소 창에서도 긴 결과만 스크롤되고 보고서/재검사/복구 이동/닫기 행동은 고정되어 있다. 별도
포인터 검사는 100행과 세 DPI에서 보고서 저장 버튼을 실제 클릭했다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 결과 | [화면](../images/catalog-integrity/integrity-review-800x600-1.png) | [화면](../images/catalog-integrity/integrity-review-800x600-1.5.png) | [화면](../images/catalog-integrity/integrity-review-800x600-2.png) |

[1440×900 결과](../images/catalog-integrity/integrity-review-1440x900-1.png)

## 남은 판정

Windows NTFS의 잠금/ACL/네트워크·외장 저장소, 전체 페이지 검사 중 취소 체감, 네이티브 파일 대화상자,
D3D12와 실제 DPI 입력·응답성은 Linux 결과로 완료 처리하지 않는다. [오너 #33](../OWNER-ACTIONS.md#33-로드맵-25-windows-카탈로그-무결성-점검보고서)에 남긴다.
손상 DB 자동 수정, RAW/XMP 내용 추측, 캐시 정본 승격, 경로 포함 무제한 감사 로그와 자동 전송은 제공하지
않는다.
