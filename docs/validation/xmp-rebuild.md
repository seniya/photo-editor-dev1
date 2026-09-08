# 카탈로그 정본 XMP 일괄 재구축·검증

> 2026-09-08 · Linux 개발 검증 · 구현/화면 `4a6aa52`
> 결정: [ADR-0051](../adr/ADR-0051-카탈로그-정본-XMP-재구축과-출력-후-검증.md) ·
> 계획: [로드맵 24](../roadmaps/roadmap_24.md)

## 확인한 사용자 결과

라이브러리 **관리 · 복구 → 카탈로그 정본에서 XMP 재구축…**에서 전체 카탈로그 또는 현재 페이지
체크 사진을 고른다. 최대 네 작업자가 UI 밖에서 RAW 위치/stamp, 동명 sidecar 공유, 링크, 1MiB,
폴더·파일 권한과 제한 XMP 파싱을 확인한다. 결과는 이미 최신, XMP 누락, 동기화 대기, 충돌 제외,
손상 제외로 안정 ID 집계하며 새 생성·소유 값 갱신·쓰기 없음·자동 제외 계획을 함께 보여 준다.

재구축 가능한 사진도 기본 포함하지 않는다. 사진별 체크 또는 **재구축 가능 전체 선택** 뒤 명시적으로
적용한다. 충돌·손상은 자동 승자를 만들지 않고 로드맵 23의 사진별 XMP 검토로 넘긴다. 누락 파일은
DB에 마지막 baseline이 있으면 그 원문의 비소유 속성을 되살리고, 기존 파일은 현재 비소유 원문을
보존하면서 앱 소유 값만 갱신한다.

적용 직전 RAW stamp, 경로, 편집·선별/revision, 동기화 상태·baseline/synced revision과 현재 XMP
바이트를 다시 검사한다. 기존 파일은 전체 원문 백업 뒤 원자 교체하고 새 파일은 `noclobber`로 공개한다.
공개 파일을 다시 제한 읽기해 계획 바이트와 비교하고, 재파싱한 소유 값이 DB와 정확히 같아야만 동기화
완료를 기록한다. 사진 편집·선별/revision은 바꾸지 않는다.

## 안전·경합 자동 검사

- 최신·누락·대기·충돌·손상 다섯 상태와 네 쓰기 계획, 전체/체크 범위, 사진별 포함/제외를 확인했다.
- 심볼릭 링크와 1MiB 초과 문서는 따라 읽거나 선택하지 않는다. 동명 RAW/JPEG, 오프라인/교체 RAW,
  읽기 전용 폴더·파일, 손상 baseline/XMP는 자동 쓰기에서 제외한다.
- 누락 sidecar는 저장 baseline의 `dc:subject` 같은 비소유 원문을 복원한다. 대기 sidecar는 이전 전체
  원문 백업을 남기고 공개 파일의 바이트·재파싱 소유 값을 확인한다.
- 계획 뒤 RAW, DB revision, 현재 XMP가 각각 바뀐 경우 쓰기를 거부한다. 첫 writer 뒤 오래된 두 번째
  카탈로그 실행도 새 파일과 동기화 완료를 덮지 않는다.
- 한 사진의 외부 변경 실패는 다른 성공과 분리되며 실패 ID만 최신 기준으로 재계획한다. 취소 뒤 아직
  시작하지 않은 사진은 DB/XMP 바이트를 유지한다.
- 결과의 상세 경로·백업은 실행 중 모달에만 있고 진단에는 범위와 상태 수만 기록한다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 카탈로그 XMP | 원문 보존·공개 후 재파싱, 유실 복원, RAW/revision/XMP 재검사, 두 writer를 포함한 `xmp_sync` 12개 통과 |
| Studio 관련 | 다섯 상태·부분 실패·취소·링크/1MiB·worker·100행 포인터 8개 통과, 1만 검사 1개 명시 제외 |
| 기본 workspace | 490개 통과, 5개 명시 성능/화면 검사 제외 · 12.82초 |
| LibRaw/Vulkan workspace | 554개 통과, 11개 명시 성능/화면 검사 제외 · 51.13초 |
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

release 검사에서 작은 합성 RAW 1만 개를 만들고 모두 누락 XMP 상태로 등록했다. 생성·등록 14.275초는
기능 비용과 분리한다.

| 구간 | 결과 |
|---|---:|
| 카탈로그 정본·baseline 1만 행 읽기 | 0.049초 |
| 최대 4-worker RAW/XMP 제한 사전 검증·계획 | 0.699초 |
| 1만 파일 적용 직전 재검사·원자 공개·재파싱/DB 확인 | 39.082초 |
| 준비된 release 검사 전체 | 54.53초 · 최대 RSS 88,420KiB(약 86.3MiB) |

최초 Cargo release 빌드를 포함한 명령은 1분 46.00초·최대 RSS 1,478,784KiB였으며 기능 상주 메모리로
사용하지 않았다. 작은 파일과 NVMe 결과는 실제 대형/복잡한 XMP, HDD·외장 장치, NTFS 잠금과 전체
창 지연을 대표하지 않는다.

## 실제 RAW·화면

DJI FC6310 DNG 복사본에 WB·노출·HSL·선별 정본을 저장하고 누락 XMP를 재구축했다. 재시작 뒤 제한
XMP 파서 값과 DB가 같고 Vulkan 256px 현상 RGBA가 정본 직접 현상과 같으며 RAW SHA-256도 유지됐다.
준비된 직접 검사는 2.21초·최대 RSS 364,240KiB(약 355.7MiB)였다. RAW 두 번 디코딩과 GPU 준비를
포함한 검사 비용이지 XMP 단독 비용이나 상주 상한이 아니다.

실제 DJI 배경과 Vulkan에서 계획/부분 결과 모달을 800×600 논리 창 100/150/200%와 1440×900 100%로
그렸다. 200%에서도 본문은 스크롤되고 재구축/충돌 검토/실패 재계획/닫기 행동은 고정 영역에 남는다.
별도 100행 검사는 세 배율에서 충돌 검토 버튼의 실제 포인터 동작을 확인했다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 쓰기 계획 | [화면](../images/xmp-rebuild/xmp-rebuild-review-800x600-1.png) | [화면](../images/xmp-rebuild/xmp-rebuild-review-800x600-1.5.png) | [화면](../images/xmp-rebuild/xmp-rebuild-review-800x600-2.png) |
| 800×600 부분 결과 | [화면](../images/xmp-rebuild/xmp-rebuild-result-800x600-1.png) | [화면](../images/xmp-rebuild/xmp-rebuild-result-800x600-1.5.png) | [화면](../images/xmp-rebuild/xmp-rebuild-result-800x600-2.png) |

[계획 1440×900](../images/xmp-rebuild/xmp-rebuild-review-1440x900-1.png)과
[결과 1440×900](../images/xmp-rebuild/xmp-rebuild-result-1440x900-1.png)도 확인했다. Linux
오프스크린은 Windows 글꼴·NTFS·파일 잠금·D3D12 표시/입력 판정을 대신하지 않는다.

## 남은 판정

Windows NTFS의 `noclobber`/원자 교체, ACL·백신/동기화 잠금, 두 프로세스, 외장 장치 분리와 D3D12
최소 창 입력은 [오너 #32](../OWNER-ACTIONS.md#32-로드맵-24-windows-카탈로그-정본-xmp-재구축검증)에
대기한다. 외부 변경 승자·손상 XMP 자동 복구, 타사 보정 의미 변환과 무제한 감사 로그는 제공하지 않는다.
Sony 밝은 원본, E2c, Nikon HE, 법률/지원/출시와 기존 Windows 미판정도 그대로다.
