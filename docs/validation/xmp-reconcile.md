# 재연결 후 XMP sidecar 일괄 검토·정합 검증

> 현재 동작 구분: 아래는 로드맵23 당시의 묶음 원자 API와 측정 기록이다.
> 2026-09-13부터 제품 UI는 [56~60 사진별 적용](xmp-application.md)을 사용한다.
> 기존 Catalog 묶음 API는 유지하지만 아래 전체 묶음 롤백을 현재 UI 계약으로 해석하지 않는다.

> 2026-09-08 · Linux 개발 검증 · 구현 `d2f9533`, 경계/화면 `1e821aa`
> 결정: [ADR-0050](../adr/ADR-0050-제한된-XMP-일괄-검토와-정본-우선-정합.md) ·
> 계획: [로드맵 23](../roadmaps/roadmap_23.md)

## 확인한 사용자 결과

라이브러리 **관리 · 복구 → XMP sidecar 일괄 검토…**에서 전체 충돌 사진 또는 현재 페이지 체크 사진을
고른다. 최대 네 작업자가 UI 밖에서 심볼릭 링크를 따라가지 않고 1MiB까지만 읽어 없음, 앱 소유 값
동일, 외부 변경, 손상/제한을 안정 ID로 집계한다. 외부 변경은 화이트 밸런스, 노출·톤, HSL, 카메라
곡선, 구도, 선별의 정확한 차이를 보여 주며 타사 키워드·저작권 같은 비소유 원문을 승패로 쓰지 않는다.

사용자는 사진별로 카탈로그 유지, 외부 가져오기, 건너뛰기를 명시한다. 적용 직전에 RAW stamp,
카탈로그 revision/전체 정본과 sidecar 원문 바이트를 다시 확인한다. 선택 묶음의 DB 변경과 복구 이력은
한 트랜잭션에서 먼저 커밋한다. 외부 선택은 파일을 바꾸지 않고, 카탈로그 선택은 기존 제한 병합기로
비소유 원문을 보존하며 이전 XMP를 백업한 뒤 원자 교체한다. 후속 파일 실패는 사진별 결과로 남아
성공 정본과 구분되며 실패 ID만 최신 기준으로 다시 검토한다.

## 안전·경합 자동 검사

- 없음·동일·외부 변경·손상, WB/톤/HSL/구도/선별 차이와 명시적 세 선택을 확인했다. 곡선도 전체
  `EditSpec`의 별도 그룹 비교 경로에 포함된다.
- 심볼릭 링크, 일반 파일 아님, 1MiB 초과, XML/RDF/네임스페이스·중복/값 오류는 선택 가능한 외부
  정본으로 만들지 않는다. 취소는 읽기와 DB 적용 전에 기존 DB/XMP를 유지한다.
- 검토 뒤 후속 DB writer가 revision을 바꾸거나 원문/RAW stamp가 달라지면 선택 묶음 전체를 롤백한다.
  복구 이력과 두 사진 혼합 선택은 재시작 뒤에도 유지된다.
- 카탈로그 유지 시 `dc:rights` 비소유 바이트가 새 문서에 남고 이전 전체 원문 백업이 만들어졌다.
  두 사진 중 한 XMP가 읽기 전용이면 DB 선택은 둘 다 보존하되 파일 성공/실패와 동기화 상태를 분리한다.
- 결과·상세 경로·백업 경로는 실행 중 모달에만 두며 진단에는 범위와 상태 수만 기록한다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 카탈로그 복구 | XMP 혼합 선택/재시작·정확한 ID·취소·후속 writer/원문·RAW 재검사를 포함한 `recovery` 14개 통과 |
| Studio 관련 | 분류/차이·혼합 선택·비소유 백업·부분 실패·링크/크기·취소·worker·100행 포인터 8개 통과, 1만 검사 1개 명시 제외 |
| 기본 workspace | 480개 통과, 4개 명시 성능/화면 검사 제외 · 11.91초 |
| LibRaw/Vulkan workspace | 543개 통과, 10개 명시 성능/화면 검사 제외 · 48.64초 |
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

release 검사에서 작은 합성 RAW와 같은 정상 XMP 1만 쌍을 만들고 카탈로그에 등록했다. 생성·등록
13.835~14.620초는 기능 비용과 분리한다.

| 구간 | 결과 |
|---|---:|
| 카탈로그 정본 1만 행 읽기 | 0.038초 |
| 최대 4-worker XMP 제한 읽기·파싱·차이 | 0.411초 |
| 적용 직전 재검사 + 1만 외부 선택 원자 DB 반영 | 2.508초 |
| 준비된 release 검사 전체 | 17.89초 · 최대 RSS 130,532KiB(약 127.5MiB) |

최초 Cargo 최적화 빌드 포함 명령은 67.45초·최대 RSS 1,498,472KiB였으며 기능 상주 메모리로 쓰지
않았다. 작은 파일과 NVMe 결과는 실제 대형/복잡한 XMP, HDD·외장 장치, 전체 창 지연을 대표하지 않는다.

## 실제 RAW·화면

DJI FC6310 DNG 복사본에 서로 다른 카탈로그 편집과 외부 XMP를 만들고 외부 선택을 반영했다. 재시작
뒤 Vulkan 256px 현상 RGBA가 외부 명세 직접 현상과 같고 RAW SHA-256 및 XMP 원문 바이트도 같았다.
준비된 직접 검사는 2.21초·최대 RSS 364,844KiB(약 356.3MiB)였으며 RAW 두 번 디코딩과 GPU 준비를
포함한 검사 비용이지 XMP 단독 비용이나 상주 상한이 아니다.

실제 DJI 배경과 Vulkan에서 검토/부분 결과 모달을 800×600 논리 창 100/150/200%와 1440×900 100%로
그렸다. 200%에서도 본문은 스크롤되고 반영/실패 재검토/닫기 행동은 고정 영역에 남는다. 별도 100행
검사는 세 배율에서 재검토 버튼의 실제 포인터 동작을 확인했다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 사진별 검토 | [화면](../images/xmp-reconcile/xmp-review-800x600-1.png) | [화면](../images/xmp-reconcile/xmp-review-800x600-1.5.png) | [화면](../images/xmp-reconcile/xmp-review-800x600-2.png) |
| 800×600 부분 결과 | [화면](../images/xmp-reconcile/xmp-result-800x600-1.png) | [화면](../images/xmp-reconcile/xmp-result-800x600-1.5.png) | [화면](../images/xmp-reconcile/xmp-result-800x600-2.png) |

[검토 1440×900](../images/xmp-reconcile/xmp-review-1440x900-1.png)과
[결과 1440×900](../images/xmp-reconcile/xmp-result-1440x900-1.png)도 확인했다. Linux 오프스크린은
Windows 글꼴·NTFS·파일 잠금·D3D12 표시/입력 판정을 대신하지 않는다.

## 남은 판정

Windows NTFS의 읽기 전용/백신·동기화 파일 잠금, 두 프로세스, 외장 장치 분리와 D3D12 최소 창 입력은
[오너 #31](../OWNER-ACTIONS.md#31-로드맵-23-windows-xmp-sidecar-일괄-검토정합)에 대기한다.
값 단위 자동 병합, 수정시각 승자, 타사 보정 렌더 호환, 무제한 감사 로그는 제공하지 않는다.
Sony 밝은 원본, E2c, Nikon HE, 법률/지원/출시와 기존 Windows 미판정도 그대로다.
