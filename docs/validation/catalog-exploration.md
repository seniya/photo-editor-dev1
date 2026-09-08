# 1만 장 카탈로그 탐색·응답성 검증

> 2026-09-08 · 로드맵 26 Linux 개발 검증 · Windows 오너 실기와 별도

## 검증 결론

합성 1만 장 카탈로그에서 지원 검색·정렬의 최악 p95는 50.317ms로 목표 100ms 미만이었다.
100페이지를 왕복하는 Studio worker p95는 42.945ms, 헤드리스 egui CPU 프레임 p95는
0.490ms로 목표 16ms 미만이었다. 이 값은 Linux/NVMe/합성 메타데이터와 헤드리스 CPU 구성 비용이며
네이티브 창 present, 디스플레이 광자 지연, Windows D3D12를 대신하지 않는다.

DB v5 이행·인덱스와 실행 계획, 늦은 페이지 세대 폐기, 가시 텍스처 해제, 현재→인접→전체 준비
우선순위, 검색 해제 위치 복원, 시작 중 입력과 경로 없는 제한 측정 보고서를 자동 검사했다.
[결정](../adr/ADR-0053-세대별-대형-카탈로그-탐색과-제한-응답성-측정.md),
[Windows 절차](../guides/catalog-exploration.md).

## 1만 장 release 표본

고정 seed의 작은 합성 파일과 카메라·촬영일·ISO·렌즈·별점·플래그·라벨 분포를 사용했다. 최초
파일 생성·등록과 release 빌드는 질의 구간에서 분리했다.

| 구간 | 결과 |
|---|---:|
| 파일 생성·FULL 등록 | 27.470초 |
| 14개 조건·각 50회 지원 질의 최악 p95 | 50.317ms |
| 조건별 최악 복합 필터 p95 | 11.544ms |
| 질의 하네스 전체 경과 / 최대 RSS | 53.47초 / 20,072KiB |
| Studio fixture 생성 | 14.641초 |
| 100페이지 worker p95 | 42.945ms |
| 헤드리스 egui CPU p95 | 0.490ms |
| Studio 준비 실행 경과 / 최대 RSS | 20.48초 / 48,324KiB |

정렬별 p95는 파일명 48.708ms, 촬영일 50.317ms, 가져온 시각 47.095ms, 별점 46.172ms 이하였고
전체 첫/끝 페이지는 각각 19.009/48.559ms였다. `EXPLAIN QUERY PLAN`에서 별점 인덱스·기본 키 조인과
필요한 정렬 임시 B-tree를 확인했다. 이는 현재 SQLite/OS 캐시 상태의 반복 표본이며 디스크 콜드
시작이라고 부르지 않는다.

페이지 100장의 전체 RGBA 논리 크기 peak는 25MiB였다. 화면 구성 뒤에는 가시 ID/revision 밖
텍스처가 해제되고 선택은 안정 ID로 남는 것을 검사했다. 가시 임계값은 특정 카드 수 고정값이 아니라
논리 창에 실제 들어오는 카드 수를 허용한다.

## 자동·실자원 검사

| 범위 | 결과 |
|---|---|
| 새 기능 경계 | 그리드 7개, 페이지 세대 1개, 썸네일 우선순위 1개, 측정 2개, 캐시 6개 통과 |
| 기본 workspace | 505개 통과, 6개 명시 성능/화면 검사 제외 · 11.69초 |
| LibRaw/Vulkan workspace | 570개 통과, 12개 명시 성능/화면 검사 제외 · 48.22초 |
| 실제 RAW/GPU | Sony 현상 중 Canon CR3 730.057ms·Hasselblad 1015.763ms 썸네일 완료, Sony 현상 p95 15.804ms |
| 정적/플랫폼 | 기본 clippy 2.17초, LibRaw clippy 2.38초, fmt 0.55초, wasm32 0.45초, LibRaw release 35.91초 통과 |

실제 RAW 명령의 최대 RSS 1,538,984KiB는 feature 컴파일·link까지 포함하므로 Studio 상주 메모리로
해석하지 않는다. GitHub Actions Linux/Windows는 정책에 따라 실행하지 않았다. 전체 검사 뒤 바꾼
테스트 fixture의 DB 버전 표시와 clippy 초기화 형식은 해당 두 테스트만 다시 실행했고, 제품 동작이
바뀌지 않아 통과한 전체 workspace를 반복하지 않았다.

## 화면

GTX 1070/Vulkan에서 1만 장, 긴 복합 필터와 진행 상태를 1440×900 100% 및 800×600
100/150/200%로 렌더해 육안 확인했다. 최소 창에서는 고급 필터가 접히고 기본 검색·정렬·페이지·현재
상태가 잘리지 않는다.

| 화면 | 100% | 150% | 200% |
|---|---|---|---|
| 800×600 | [화면](../images/catalog-exploration/library-scale-800x600-1.png) | [화면](../images/catalog-exploration/library-scale-800x600-1.5.png) | [화면](../images/catalog-exploration/library-scale-800x600-2.png) |

[1440×900 화면](../images/catalog-exploration/library-scale-1440x900-1.png)

## 남은 판정

Windows NTFS의 실제 대형 RAW/HDD·외장 장치, D3D12 네이티브 프레임·입력·DPI, 재시작 콜드 캐시와
두 실행 경합은 [오너 #34](../OWNER-ACTIONS.md#34-로드맵-26-windows-1만-장-카탈로그-탐색응답성)에
남긴다. 5만 장, 원격 카탈로그, 전체 텍스트 색인과 무제한 텔레메트리는 이번 완료 범위가 아니며
[로드맵 27](../roadmaps/roadmap_27.md)에서 로컬 5만 장 확장을 다룬다.
