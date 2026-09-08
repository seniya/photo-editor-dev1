# 이동 후 원본 루트 일괄 재연결 검증

> 2026-09-08 · Linux 개발 검증 · 구현 체크포인트 `2b8a709`, 후속 경계/화면 `5361288`
> 결정: [ADR-0049](../adr/ADR-0049-내용-확인-원본-루트-일괄-재연결.md) ·
> 계획: [로드맵 22](../roadmaps/roadmap_22.md)

## 확인한 사용자 결과

라이브러리 **관리 · 복구 → 원본 루트 일괄 재연결…**에서 전체 오프라인 사진 또는 현재 페이지
체크 사진을 고른다. 인벤토리는 저장 위치를 실제 파일과 대조해 온라인/누락/변경과 이동 전 SHA-256
부재를 집계하고 이전 공통 루트를 제안한다. 사용자가 이전 루트, 새 루트와 ASCII 대소문자 정책을
명시하면 `/`·`\` 경계를 성분 단위로 해석해 이전/후보 경로와 제외 이유를 저장 전에 표시한다.

후보는 최대 네 작업자로 SHA-256을 확인한다. 같은 내용으로 확인된 사진만 명시적 적용 대상이 되며,
적용 직전에 전부 다시 해시하고 한 DB 트랜잭션에서 위치를 바꾼다. 편집·선별·안정 ID/revision은
유지하고 새 위치 XMP는 충돌 검토 상태가 된다. RAW 및 이전/새 XMP 원문은 이동·복사·삭제하지 않는다.
누락·변경·권한/읽기 실패는 사진별로 남고 실패 ID만 최신 기준으로 다시 검토할 수 있다. 매핑과 상세
경로는 실행 중 수명이며 진단에는 집계만 남는다.

## 안전·경합 자동 검사

- Windows/Unix 구분자, 성분 접두사, 다른 볼륨 공통 루트 부재, ASCII 대소문자 정책과 대소문자 무시
  중복 후보를 검사했다. `.`/`..`, 상대 새 루트, 루트 밖 경로는 적용 전에 거부한다.
- 내용 해시 부재, 후보 누락, 크기가 비슷한 다른 내용, 취소와 접근 실패를 적용 후보로 만들지 않는다.
  4-worker 결과는 안정 ID 행으로 되돌아오며 순서가 달라도 다른 사진에 붙지 않는다.
- 적용 전 후보 교체, 취소, 같은 후보 중복, 이미 등록된 위치와 다른 DB writer의 선행 위치 변경에서
  전체 트랜잭션이 롤백된다. 다른 writer가 저장한 후속 편집은 그대로 남는다.
- 성공 뒤 재시작해도 새 위치와 편집/별점/revision이 유지된다. 이전·새 XMP 바이트는 모두 불변이고
  동기화 상태만 `conflict`가 된다. worker의 인벤토리→후보→해시→적용→페이지 갱신도 확인했다.
- 메모리 썸네일/프리뷰와 작업 세대는 적용 ID에 대해 폐기한다. 디스크 캐시는 새 후보 stamp로 키를
  다시 만들며 stamp까지 같은 재사용은 SHA-256 동일 후보에만 가능하다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 카탈로그 복구 관련 | 원자 일괄 적용/재시작, 늦은 파일 교체, 취소, 두 writer·후속 편집, XMP 원문, 지정 ID 인벤토리를 포함한 `recovery` 11개 통과 |
| Studio 관련 | 경로/복수 후보, 부분 실패, 취소, 긴 100행 최소 창 포인터, worker 통합 7개 통과 · 1만 검사는 명시 제외 |
| 기본 workspace | 469개 통과, 3개 명시 성능/화면 검사 제외 · 11.82초 |
| LibRaw/Vulkan workspace | 531개 통과, 9개 명시 성능/화면 검사 제외 · 47.71초 |
| 정적/플랫폼 | 기본/LibRaw 전체 workspace clippy, fmt, `photo-core` wasm32, LibRaw studio release 통과 |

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

## 1만 사진 표본

release 검사에서 100개 하위 폴더의 합성 원본 1만 개를 등록·해시한 뒤 같은 내용의 새 루트를 만들고
이전 파일을 오프라인으로 만들었다. 합성 파일 생성·등록·최초 해시 28.068초는 재연결 기능 비용과
분리한다.

| 구간 | 결과 |
|---|---:|
| 오프라인 인벤토리 | 0.026초 |
| 1만 후보 경로/존재 미리보기 | 0.026초 |
| 최대 4-worker 첫 SHA-256 | 0.047초 |
| 적용 직전 재해시 + 단일 DB 트랜잭션 | 0.652초 |
| release 검사 실행 전체 | 29.31초 · 최대 RSS 51,444KiB(약 50.2MiB) |

Cargo 최적화 컴파일을 포함한 첫 명령은 73.70초·최대 RSS 1,404,844KiB였으며 기능 상주 메모리로
쓰지 않았다. 합성 파일이 작아 대형 RAW 총 바이트 처리량이나 네트워크 디스크 성능을 대표하지 않는다.

## 실제 RAW·화면

DJI FC6310 DNG 복사본을 이전 루트에서 새 루트로 옮기고 해시 검토/원자 적용했다. 재연결 전후
Vulkan 256px 현상 RGBA가 같고 RAW SHA-256도 불변이었다. 직접 검사 실행은 5.05초, 최대 RSS
367,384KiB(약 358.8MiB)였으며 RAW를 두 번 디코드하고 GPU를 준비한 전체 검사 비용이지 재연결
단독 비용이나 상주 상한이 아니다.

실제 DJI 프리뷰와 Vulkan에서 매핑/결과 모달을 800×600 논리 창의 100/150/200%와 1440×900
100%로 그렸다. 200%에서도 긴 경로 본문은 스크롤되고 새 루트/미리보기 또는 적용/재검토/닫기 행동은
고정 영역에 남는다. 100행 결과의 재검토 버튼 실제 포인터와 Escape 취소/닫기도 자동 검사했다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 루트 매핑 | [화면](../images/source-relink/relink-mapping-800x600-1.png) | [화면](../images/source-relink/relink-mapping-800x600-1.5.png) | [화면](../images/source-relink/relink-mapping-800x600-2.png) |
| 800×600 내용 결과 | [화면](../images/source-relink/relink-review-800x600-1.png) | [화면](../images/source-relink/relink-review-800x600-1.5.png) | [화면](../images/source-relink/relink-review-800x600-2.png) |

[매핑 1440×900](../images/source-relink/relink-mapping-1440x900-1.png)과
[결과 1440×900](../images/source-relink/relink-review-1440x900-1.png)도 직접 확인했다.
Linux 오프스크린 화면은 Windows 글꼴·파일 선택·DPI·D3D12 입력 판정을 대신하지 않는다.

## 남은 판정

Windows NTFS의 드라이브 문자/UNC·대소문자, 실제 HDD/외장 드라이브의 긴 해시 취소/권한/파일 교체,
두 실행과 D3D12 최소 창 입력은 [오너 #30](../OWNER-ACTIONS.md#30-로드맵-22-windows-원본-루트-일괄-재연결)에
대기한다. 이동 전에 해시를 만들지 않은 이미 오프라인 사진, 영구 루트 별칭, 디스크 전체/네트워크/
클라우드 검색과 XMP 자동 이동·병합은 지원하지 않는다. Sony 밝은 원본, E2c, Nikon HE,
법률/지원/출시와 기존 Windows 미판정도 그대로다.
