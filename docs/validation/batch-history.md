# 제한된 일괄 작업 이력·복구 검증

> 2026-09-08 · Linux 개발 검증 · 체크포인트 `afa9423`, `6f9f58d`와 후속 표시 보강
> 결정: [ADR-0047](../adr/ADR-0047-제한된-일괄-이력과-안전한-후속-행동.md) ·
> 계획: [로드맵 20](../roadmaps/roadmap_20.md)

## 확인한 사용자 결과

일괄 사전 설정·보정 복사·성공분 되돌리기 결과는 카탈로그 옆 버전 1 JSON에 최근 100건,
직렬화 1MiB 이내로 저장된다. 사진마다 안정 ID, 작업 전후 revision, 성공/실패와 제한된 오류만
기록하며 원본 경로와 보정 숫자는 복제하지 않는다. 당시 기본/사용자/복사 출처 이름·강도·그룹은
스냅숏이어서 정의를 바꾸거나 삭제해도 거짓으로 현재 이름을 붙이지 않는다.

‘일괄 이력…’에서 여러 작업과 상세를 보고 현재 페이지/페이지 밖/누락 사진을 구분한다. 사진 열기는
현재 카탈로그에서 안정 ID를 다시 찾으며 미저장 현재 보정이 있으면 먼저 저장하도록 막는다. 실패는
사용자가 체크한 항목만 현재의 정확히 일치하는 정의/클립보드와 최신 사진 revision으로 새 검토한다.
과거 성공분 undo는 재시작 뒤 복원하지 않으며 현재 revision 차이를 후속 편집으로 표시한다.

## 저장·복구·경합

- 같은 폴더의 임시 파일을 모두 쓰고 동기화한 뒤 교체한다. 성공 전에는 메모리 정본을 바꾸지 않는다.
- 이력 쓰기 실패는 이미 성공한 사진 DB/XMP 저장을 rollback하지 않는다. 새 결과와 오류는 실행 중
  메모리에 남는다.
- 두 writer가 추가한 유효 v1은 잠금 안에서 최신 바이트를 다시 읽어 ID로 병합한다. 삭제 중 다른
  실행의 변경, 남은 잠금, 절단 JSON, 미래 버전, 잘못된 값과 1MiB 초과는 원문을 덮지 않는다.
- DB와 이력 파일을 함께 이동하면 절대 카탈로그 경로가 없어 새 위치에서 읽는다. 카탈로그 백업은
  이력을 자동 포함하지 않는다. 복원 대상에 기존 이력이 있으면 다른 카탈로그 것으로 격리해 연결·
  덮어쓰지 않는다.
- 개별/전체 삭제는 이력 파일만 바꾸며 카탈로그 DB, RAW/XMP, 사용자 정의와 workspace를 바꾸지 않는다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 이력 관련 debug | v1 왕복·100건/1MiB 상한·삭제·손상/잠금/Unix 권한·동시 병합·경로 이동/복원 격리·출처 재검토·저장 실패 메모리 보존·UTC 표시 8개 통과 |
| worker/UI 통합 | 재시작 복원/undo 비복원, 페이지 밖 선택 실패 최신 검토, 기존 부분 실패/revision 충돌 통과 |
| 기본 workspace 기준점 | 449개 통과, 1개 명시 성능 검사 제외. 이후 UTC 표시·권한 실패 보강은 관련 8개로 재검증 |
| LibRaw/Vulkan workspace 기준점 | 508개 통과, 7개 명시 성능/화면 검사 제외. 이후 표시 보강은 실제 Vulkan 캡처로 재검증 |
| 정적/플랫폼 | 기본·LibRaw `clippy -D warnings`, fmt, `photo-core` wasm32, LibRaw studio release 빌드 통과 |

첫 전체 studio 실행은 148개 통과/10개 실패였다. 원인은 사진 결과 뒤 도착한 이력 append 이벤트가
다음 재검토/undo의 `busy`를 해제한 것이었다. 이력 삭제 요청만 그 잠금을 소유하도록 분리한 뒤
studio 158개와 후속 전체 범위를 통과했다. 제품 데이터 손상은 없었다.

실행한 주요 명령은 다음과 같다. GitHub Actions Linux/Windows는 실행하지 않았다.

```bash
cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan \
  cargo test --workspace --features studio/libraw,photo-raw/libraw
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets \
  --features studio/libraw,photo-raw/libraw -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build --release -p studio --features libraw
```

## 실제 RAW·화면·자원 범위

DJI FC6310 DNG의 복사본 3장 중 2장을 보정 복사로 검토/저장했다. DB 재개, XMP와 수동 명세의
GPU 픽셀 일치, RAW 원본 바이트 보존에 더해 이력 파일에 임시 원본 폴더가 포함되지 않음을 확인했다.
이는 DJI 한 모델의 Linux/Vulkan 회귀이며 새 카메라 색 품질이나 Windows D3D12 판정이 아니다.

release 이력 검사 실행 파일 8개는 0.23초, 최대 RSS 12,052KiB(약 11.77MiB)였다. 저장 105회,
손상/경합, 100작업 목록과 한 작업 100사진의 800×600 세 배율 구성을 포함한다. Cargo를 통한 최초
후속 release 명령 37.70초·최대 RSS 1,344,488KiB는 최적화 컴파일/링크를 포함하므로 기능 상주 메모리로
쓰지 않는다. 전체 실제 창 지연, 장기 디스크 내구성, Windows 교체 의미를 판정한 값도 아니다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 이력 상세 | [화면](../images/batch-history/batch-history-800x600-1.png) | [화면](../images/batch-history/batch-history-800x600-1.5.png) | [화면](../images/batch-history/batch-history-800x600-2.png) |

[1440×900 100% 화면](../images/batch-history/batch-history-1440x900-1.png)도 확인했다. 저장 시각은
플랫폼 설정과 무관한 읽기 쉬운 UTC로 표시된다. 200%에서 선택 실패 재검토·개별/전체 삭제·닫기가
고정 영역에 남고 Tab 포커스와 Esc 닫기를 자동 검사했다.
Linux 오프스크린 캡처는 Windows 실제 글꼴·DPI·포인터 지연을 대신하지 않는다.

## 남은 판정

Windows 실제 파일 교체/잠금, D3D12 창의 포인터·키보드·DPI와 100건 목록 반응은
[오너 #28](../OWNER-ACTIONS.md#28-로드맵-20-windows-일괄-이력복구후속-행동)에 대기한다.
전원 차단 내구성, 무제한 감사 로그, 이력의 DB 백업 자동 포함은 보장하지 않는다. Sony 밝은 원본,
E2c, Nikon HE, 법률/지원/출시와 기존 Windows 미판정도 그대로다.
