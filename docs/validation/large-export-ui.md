# 대형 출력·작업 공간 검증 — 로드맵 07

기준: 2026-09-06 · Linux Mint 22.3 / GTX 1070 / Vulkan · 코드 `47f965a`와 후속 썸네일 출처 표시.
**07-A~H 개발·Linux 검증 완료. Windows/D3D12·실제 창/OS DPI·오너 workflow 판정은 별도 대기다.**

## 출력 경로와 범위

[ADR-0032](../adr/ADR-0032-출력-타일-상한과-구도-축소-결합.md)의 1024 타일과
방향/구도/면적 평균 결합, PNG 행 스트림을 구현했다. 상한은 768MiB 그대로이며
`센서 + 원본 RGBA + 최종 RGBA + 64MiB`의 논리 예산이다. 최종 한 변은 65535px 이하.
전체 프로세스 RSS·LibRaw 내부 unpack·UI·드라이버의 상한은 아니다.

보유 실제 RAW 14개 × 원본/320/1600을 개별 release 프로세스로 전후 측정했다.
기존에도 13개가 성공하며 Nikon HE 3회는 디코더에서 거부한다. 예산으로 거부되는 실제
코퍼스는 없었다. 이 표는 **JPEG**이며 PNG는 합성/출력 인코더/실제 큐 회귀에서 별도 확인했다.
[42행 측정값·크기·단계 시간·전후 예산 CSV](large-export-measurements.csv).

| RAW / 현상 크기 | 원본·320·1600 JPEG | RSS 전→후 MiB (1600) | 관측 GPU 전→후 MiB |
|---|---|---:|---:|
| Apple_iPhone12Pro.DNG · 4032x3024 | 모두 성공 | 447.50 → 413.77 | 159 → 17 |
| Canon_5D_Mark_IV.CR2 · 6744x4502 | 모두 성공 | 484.92 → 449.46 | 123 → 25 |
| Canon_EOS_R5m2_CRAW.CR3 · 8222x5488 | 모두 성공 | 612.68 → 539.80 | 115 → 25 |
| DJI_FC6310.DNG · 5472x3648 | 모두 성공 | 454.54 → 389.07 | 139 → 25 |
| Fujifilm_X-T50_xtrans.RAF · 7752x5178 | 모두 성공 | 561.75 → 506.12 | 139 → 25 |
| Hasselblad_CFV-50c.3FR · 8272x6200 | 모두 성공 | 600.17 → 570.80 | 115 → 25 |
| Leica_SL2.DNG · 8392x5613 | 모두 성공 | 619.87 → 545.37 | 114 → 25 |
| Nikon_Z8_high_efficiency.NEF | 디코더 미지원 | — | — |
| Nikon_Z8_lossless_14bit.NEF · 8280x5520 | 모두 성공 | 609.85 → 536.49 | 114 → 25 |
| OM_System_OM-3.ORF · 5220x3912 | 모두 성공 | 457.95 → 390.93 | 143 → 25 |
| Panasonic_S5M2.RW2 · 6008x4008 | 모두 성공 | 479.50 → 412.26 | 113 → 25 |
| Sigma_SD1_Merrill_foveon.X3F · 4807x3205 | 모두 성공 | 462.51 → 437.94 | 122 → 17 |
| Sony_A1_lossless_compressed.ARW · 8660x5784 | 모두 성공 | 645.29 → 568.19 | 114 → 25 |
| Sony_A4_owner_sample.ARW · 4624x3080 | 모두 성공 | 503.96 → 468.86 | 167 → 49 |

각 프로세스는 cold GPU 디바이스, OS 파일 캐시는 같은 세션의 warm 조건이다.
RSS는 `/proc` VmRSS/VmHWM, GPU는 `nvidia-smi`를 약 50ms+명령 지연 간격으로 읽었다.
표의 GPU/RSS는 관측 피크이며 더 짧은 피크를 놓칠 수 있다. 특히 비CFA의 17MiB 관측을
절대 상한으로 보지 않는다. 프로세스 측정에는 GPU 초기화·임시 출력/테스트 teardown이 포함된다.

기준선 스크립트의 `.gitkeep` 3회는 비RAW 입력으로 제외했고 최종 목록 필터를 고쳤다.
첫 후측정 일부는 합성 검사와 겹쳐 채택하지 않았다. 위 표는 전체 통합 종료 뒤의 단독 최종 측정이다.

## 버퍼 수명과 단계 비용

| 단계 | 유지하는 버퍼 / 경계 |
|---|---|
| 디코더 | LibRaw unpack과 RawFrame 사본이 일시 공존할 수 있다. 디코더 반환 후 내부 파일 객체는 해제 |
| 현상 | RawFrame + 센서 방향 RGBA 한 개 + 1024² 이하 타일 업로드/출력/readback |
| 방향·구도·축소 | RawFrame + 원본 RGBA + 최종 RGBA. 원본/최종 사이에 방향/구도 전체 사본 없음 |
| JPEG/PNG 인코딩 | 작업 큐는 RawFrame을 먼저 놓음. 최종 RGBA + JPEG 기본 interleaved 행 / PNG 행 스트림 |
| 공개 | tempfile sync 후 취소 확인, persist_noclobber. 실패/경합 시 기존 파일과 원본 보존 |

Hasselblad 8272×6200은 센서 105,579,392B, 원본 RGBA 205,145,600B다.
기존 예상 721,016,192B. 긴 변 1600의 최종 1600×1199를 반영한 새 예상은
385,507,456B(약 367.65MiB)다. 디코더 내부 비용을 줄였다는 주장은 아니다.

| Hasselblad 1600 구간 | 기존 | 새 경로 |
|---|---:|---:|
| 디코드 | 872.970ms | 890.098ms |
| GPU 준비·현상·구도 (기존 측정) | 581.423ms | GPU 타일 현상 485.041ms |
| 축소+JPEG (기존 묶음) | 318.345ms | 구도/축소 311.934ms + JPEG 30.109ms |

새 현상 단계 시간은 타일/원본 버퍼 작업을 재며 GPU 초기화는 바깥 render 시간에 포함된다.
구간 경계가 달라 합계 비교는 CSV의 프로세스 시간으로 확인한다. 메모리는 줄었지만
개별 사진의 처리 시간이 일률적으로 빨라진 것은 아니다. 1024 타일 직렬 처리의 왕복 비용이 있다.

## 품질·보존·반복 회귀

- 8방향 × 3구도 × 5축소 크기 × 3이미지 크기를 기존 순차 버퍼 경로와 바이트 대조.
  비정수 면적 가중치, 흑백 미세 패턴, 투명 경계, 무축소 바이트 보존도 통과했다.
- 실제 DJI/Fuji X-Trans/iPhone 비CFA의 홀수 활성 원점·1031×1041에서 1024 타일 경계를
  단일 GPU 타일과 비교해 바이트 일치했다. WB·노출·HSL 보정을 포함한다.
- 공간 부족·부분 쓰기·공개 직전 취소·동명 경합에서 임시 파일 정리/기존 파일 보존.
  원본 행 중 취소와 JPEG/PNG writer의 쓰기/flush 취소를 확인했다.
- 실제 두 RAW의 보정 복사·재시작·JPEG/PNG 출력 큐는 성공/부분 충돌/취소 후 정상 종료했다.
  저장·XMP/원본 불변은 기존 통합 회귀와 아래 반복 검사에서 확인했다.
- 합성 60MP의 이전 예산은 840,000,000B로 거부 대상이다. 새 경로는 세로 방향 원본
  6000×10000 / 192×320 / 960×1600 PNG의 모든 픽셀을 확인했다. 단독 최종 2.886초,
  `/usr/bin/time` 최대 RSS 837.91MiB, 관측 GPU 25MiB. 실제 카메라 지원 판정이 아니다.
- 실제 DJI의 보정·DB/XMP 저장·320 JPEG·종료/재시작 8회는 최종 4.848초,
  최대 RSS 446.68MiB, 관측 GPU 25MiB였다. 2→8회 종료 RSS 증가 5.04MiB,
  회차 최대 시간 677.04ms. 앞선 06의 동일 하네스는 5.152초·508.35MiB·139MiB였다.
  8회 소량 반복은 장시간 누수 부재나 전체 UI 지연 판정이 아니다.

## 화면과 workflow

[시안/참고 출처](../design/studio-workspace.md), [ADR-0033](../adr/ADR-0033-사진-중심-작업-공간과-공유-캔버스.md).
같은 DJI 사진과 12장 fixture를 실제 egui 도형·시스템 한글 폰트·egui-wgpu/Vulkan으로 그렸다.
1440×900, 800×600 논리 크기와 1/1.5/2배에서 확인했다. OS 창/입력이 없는 오프스크린 캡처다.
히스토그램은 비교용 동일 1600px fixture이며 제품의 백그라운드 표본(512px 이하)과 구분한다.
사진은 코퍼스의 CC0 DJI 샘플이며 오너 Sony 사진을 문서 이미지에 넣지 않았다.

| 화면 | 변경 전 | 변경 후 |
|---|---|---|
| 라이브러리 1440×900 | [전](../images/roadmap07/library-before.png) | [후](../images/roadmap07/library-after.png) |
| 현상 1440×900 | [전](../images/roadmap07/develop-before.png) | [후](../images/roadmap07/develop-after.png) |
| 최소 창 라이브러리 | [전](../images/roadmap07/library-small-before.png) | [후](../images/roadmap07/library-small-after.png) |
| 최소 창 현상 | [전](../images/roadmap07/develop-small-before.png) | [후](../images/roadmap07/develop-small-after.png) |
| 출력 800×600 / 200% | — | [기본](../images/roadmap07/export-small-after.png) · [200%](../images/roadmap07/export-200-after.png) |

| 동일 작업 | 기존 | 현재 / 개발 근거 |
|---|---|---|
| 사진 A 보정→B | 라이브러리→카드 2회, 화면 전환 | 하단 B 또는 → 1회, 현상 유지. 실제 App/DB 저장 후 열기 회귀 |
| 저장·출력 | 긴 패널 아래로 스크롤 | 고정 상단 도구/출력. 두 사진 폼의 실제 시작 버튼 클릭 검사 |
| 1600 출력 설정 | 긴 변 수치 입력 | 1600px 프리셋 1회. Options/Action 입력 회귀 |
| 라이브러리 선별 | 비활성 보정 패널·반복 관리 버튼 | 전체 폭 카드·가시 행, 촬영/복구는 접기/메뉴. 제목 좌표·열 간격 회귀 |
| 보정 초기화 | 보정 전체/WB 초기화 중심 | 공통 개별 ↺. 실제 포인터 값 변경 검사 |
| 작업 재개 | 사진별 DB 값 복원 | 같은 계약 유지. 미저장/DB 저장/XMP 상태 구분 검사·실제 8회 재시작 |

최종 검토에서 카메라 프리뷰 출처 라벨 누락을 발견해 복원했다. 해당 그리드 7검사·관련
LibRaw clippy와 라이브러리 재캡처로 확인했고 출력/GPU 처리 코드는 바꾸지 않아 전체 검사를
반복하지 않았다. 페이지 선택/사진 선택은 체크/테두리로 구분하고 키보드·최소 창의 패널
접기·캔버스 범위·좌우 키의 모달/수정키/반복 보호를 테스트했다.

실제 Windows 전체 작업 완주/가독성/네이티브 입력·신규 사용자 10분 목표는 미판정이다.
[Windows PowerShell 절차](../guides/workspace-large-export.md)와 OWNER-ACTIONS #15로 이관한다.
새 P0/P1 오너 보고는 이번 작업 중 도착하지 않았다. O4/O5/O6/C1 등 기존 대기는 유지한다.

## 통합 검사 — 구현 `47f965a`

기존 GPU/RAW/색/저장·복구·큐/앱 의존 경로와 UI 통합 영향이 있어 넓게 실행했다.
실제 GPU를 요구하는 환경으로 두 구성을 검사했으며 조용한 어댑터 건너뜀을 허용하지 않았다.

| Linux 명령 범위 | 결과 | 빌드 포함 벽시계 |
|---|---|---:|
| workspace 기본 | 354 통과, 명시 ignored 1 | 7.718초 |
| workspace LibRaw | 410 통과, 명시 ignored 5 | 43.463초 |
| 전체 all-targets clippy LibRaw/기본 | 둘 다 통과 | 1.277 / 1.157초 |
| fmt | 통과 | 0.326초 |
| photo-core wasm32 | 통과 | 0.131초 |
| release studio 테스트 바이너리 | 빌드 통과 | 22.504초 |
| release studio 앱 | 빌드 통과 | 20.200초 |

명시 ignored의 코퍼스/합성/반복/화면 검사는 위 별도 측정으로 구분한다. 기존 1만 행
규모 벤치는 이번 단계에서 반복하지 않았다. 의존성·패키징 도구 변경이 없어 Python/PowerShell
고지·설치 검사는 생략했다. Windows 빌드/창/실기와 CI는 미실행이다.

## 재현과 실패 기록

Linux 영향 범위 검사는 STATUS §6과 같다. 측정의 원본 로그는
`target/task-timing/roadmap07/`, 지속 보관한 요약은 이 문서와 CSV다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw export
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw synthetic_large_export_probe -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_EXPORT_PROBE=Hasselblad_CFV-50c.3FR PHOTO_EXPORT_EDGE=1600 cargo test --release -p studio --features libraw large_raw_export_probe -- --ignored --nocapture
```

화면은 `PHOTO_UI_CAPTURE_DIR`에 새 절대 경로를 지정하고 ignored
`screenshot_tests::capture_workspaces`를 실행한다. 선택적 `PHOTO_UI_CAPTURE_WORKSPACE=library`로
라이브러리만 기록할 수 있다. 기존 파일은 덮지 않는다.

테스트 API/타입·상수 assertion, 취소 fixture, 카드의 부모 수평 배치 상속, 폰트 글리프,
DPI 초기 재배치/반복 키 정규화 및 의도적 미구현은 [연구 과제 §23](../research/research-agenda.md#23-로드맵-07-출력ui-조사-2026-09-06)에 남겼다.
