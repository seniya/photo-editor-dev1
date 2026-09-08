# 이동 가능한 카탈로그 작업 묶음 검증

> 2026-09-08 · Linux 개발 검증 · 구현 체크포인트 `4f02180`와 21-L 후속 보강
> 결정: [ADR-0048](../adr/ADR-0048-제한-컨테이너와-새-디렉터리-작업-묶음-복원.md) ·
> 계획: [로드맵 21](../roadmaps/roadmap_21.md)

## 확인한 사용자 결과

라이브러리의 **관리 · 복구 → 작업 묶음 백업…**은 현재 사진의 미저장 편집을 먼저 SQLite에
커밋하고 카탈로그 DB, 현재 작업 공간, 사용자 사전 설정, 일괄 이력을 하나의 `.pewb` 파일에
저장한다. 세 부속 파일은 각각 제외할 수 있다. 검토 화면은 DB의 RAW 원래 경로·파일명·촬영 정보,
작업 공간의 최근 출력 폴더가 개인정보일 수 있음을 알리고 RAW/XMP 원문, 썸네일·프리뷰 캐시,
출력·실행 파일은 넣지 않는다고 구분한다.

복원은 묶음 전체를 먼저 검사하고 선택 항목을 다시 보여 준다. 존재하지 않는 새 디렉터리만 받아
임시 형제 디렉터리에서 DB 무결성/외래 키와 부속 의미 형식을 확인한다. workspace v1~v3와 사용자
정의 v1의 내부 카탈로그 경로는 새 `<복원 폴더>/catalog.sqlite`로 바꾼다. 모든 필수 검사가 끝난
뒤 디렉터리를 한 번에 공개하고 앱을 복원 카탈로그로 전환한다. RAW 원래 경로는 추측해 바꾸지 않아
다른 PC에서는 오프라인일 수 있다.

## 형식·손상·경합

- `.pewb` v1은 8바이트 magic, 최대 64KiB JSON manifest, 압축하지 않은 순차 payload다. DB 512MiB,
  workspace/정의 각 64KiB, 이력 1MiB, 전체 600MiB가 상한이다.
- manifest는 네 고정 역할/파일명, 필수 여부, 크기와 SHA-256을 담는다. 미래 버전·알 수 없는 필드/
  인코딩, 중복 역할/이름, 절대·하위·상위 경로, 0/초과 크기, 합계 차이, 절단·후행 바이트와 해시
  불일치를 공개 전에 거부했다. `stored` 외 인코딩을 거부해 압축 폭탄 경로가 없다.
- 새 묶음은 같은 디렉터리 임시 파일을 동기화한 뒤 `persist_noclobber`로 공개한다. 복원은 새 임시
  디렉터리를 동기화한 뒤 이름 변경한다. 기존 파일/디렉터리, 취소, 두 writer와 같은 묶음 재복원에서
  기존 자료를 덮지 않고 공개된 반쪽 복원 디렉터리를 남기지 않았다.
- 구조와 SHA-256이 맞지만 선택 부속 JSON 의미가 손상·미지원이면 카탈로그 DB 복원은 유지하고 해당
  부속만 제거해 진단한다. 구조/해시가 틀린 묶음은 신뢰 경계 실패로 전체 거부한다.
- 복원 뒤 과거 일괄 이력 목록은 돌아오지만 undo 후보는 복원하지 않는다. 캐시는 새 카탈로그 옆에
  비어 있는 상태로 다시 생성한다.

## 자동 검사

| 범위 | 결과 |
|---|---|
| 묶음 관련 debug | 완전 왕복/경로 재결합, 선택 제외, 손상·절단·후행/악의적 manifest, 부속 진단, 취소·충돌, 두 writer/재복원, 최소 창 세 배율 7개 통과 |
| worker/App 통합 | 미저장 편집 선행 커밋, 현재 workspace 포함, 복원 카탈로그 전환 1개 통과 |
| 실제 RAW | DJI FC6310 DNG 외부 경로 유지, 원본 SHA-256 불변, 묶음에 RAW 바이트 비포함 1개 통과 |
| 기본 workspace | 457개 통과, 2개 명시 성능 검사 제외 · 11.3초 |
| LibRaw/Vulkan workspace | 518개 통과, 8개 명시 성능/화면 검사 제외 · 49.0초(컴파일 6.61초, 실행 42.4초) |
| 정적/플랫폼 | 기본/LibRaw 전체 workspace clippy, fmt, `photo-core` wasm32, LibRaw studio release 통과 |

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
cargo build -p studio --release --features libraw
```

## 1만 사진·최대 부속 표본

release 검사에서 합성 파일 1만 개를 등록하고 사용자 정의 64개, 일괄 이력 100건, workspace 선택
ID 100개를 채웠다. 합성 파일 생성·SQLite 등록 14.459초는 묶음 기능 비용과 분리한다.

| 구간 | 결과 |
|---|---:|
| `.pewb` 생성 | 0.050초 |
| 전체 구조·SHA-256 검사 | 0.005초 |
| 새 디렉터리 복원·DB 검증 | 1.441초 |
| 묶음 크기 | 10,329,608바이트(약 9.85MiB) |
| release 검사 실행 전체 | 16.18초 · 최대 RSS 29,080KiB(약 28.4MiB) |

Cargo를 통한 첫 release 명령 57.54초·최대 RSS 1,427,172KiB에는 최적화 컴파일/링크가 포함되어
기능 상주 메모리로 쓰지 않았다. 표본 DB가 600MiB 상한보다 작다는 확인이며 대형 외부 디스크의
실제 처리량, 전원 차단 내구성과 Windows NTFS 교체 성능을 판정하지 않는다.

## 화면

실제 DJI 프리뷰와 Vulkan에서 백업/복원 검토를 800×600의 100/150/200%와 1440×900 100%로
그렸다. 200%에서도 포함 체크와 경고가 스크롤되고 실행/닫기 버튼은 고정 영역에 남는다. Tab 포커스와
Escape 닫기/작업 취소도 자동 검사했다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 백업 검토 | [화면](../images/catalog-bundle/bundle-backup-800x600-1.png) | [화면](../images/catalog-bundle/bundle-backup-800x600-1.5.png) | [화면](../images/catalog-bundle/bundle-backup-800x600-2.png) |
| 800×600 복원 검토 | [화면](../images/catalog-bundle/bundle-restore-800x600-1.png) | [화면](../images/catalog-bundle/bundle-restore-800x600-1.5.png) | [화면](../images/catalog-bundle/bundle-restore-800x600-2.png) |

[백업 1440×900](../images/catalog-bundle/bundle-backup-1440x900-1.png)과
[복원 1440×900](../images/catalog-bundle/bundle-restore-1440x900-1.png)도 직접 확인했다.
Linux 오프스크린 캡처는 Windows 실제 글꼴·대화상자·DPI·포인터 지연을 대신하지 않는다.

## 남은 판정

Windows 실제 파일 대화상자, NTFS의 새 파일/디렉터리 공개·잠금/권한/취소, 다른 드라이브 복원과
D3D12 최소 창 입력은 [오너 #29](../OWNER-ACTIONS.md#29-로드맵-21-windows-카탈로그-작업-묶음)에
대기한다. 암호화·서명, 온라인/증분 백업, 600MiB 초과 DB, 기존 디렉터리 병합과 RAW 자동 경로
변경은 지원하지 않는다. Sony 밝은 원본, E2c, Nikon HE, 법률/지원/출시와 기존 Windows 미판정도
그대로다.
