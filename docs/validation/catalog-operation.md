# 5만 장 카탈로그 가져오기·장시간 운용 검증

> 2026-09-09 · 로드맵 27 Linux 개발 검증 · Windows 오너 실기와 별도

## 검증 결론

Linux/ext4/NVMe의 고정 합성 5만 장에서 파일 생성 1.170초, 최대 32장 chunk 등록 24.901초였고,
처음/중간/끝과 모든 지원 필터·정렬의 최악 p95는 155.882ms로 베타 목표 200ms 미만이었다.
Studio의 500페이지 worker 왕복 p95는 96.622ms, 헤드리스 egui CPU 프레임 p95는 0.453ms였다.
합성 작은 파일과 OS 파일 캐시를 사용한 값이므로 실제 5만 RAW 총 바이트, 콜드 HDD/외장 장치,
Windows NTFS/D3D12 입력·present 성능을 대신하지 않는다.

DB v6의 제한 chunk와 가져오기 체크포인트, 재시작/원본 변경/중복 정합, 동시 탐색·편집, 동적 질의와
안정 정렬 인덱스, 진행·취소·재개 UI, 경로 없는 import/WAL 지표를 자동 검사했다.
프레임·질의 20표본 전과 가져오기/WAL 무표본 상태는 통과로 꾸미지 않고 `INSUFFICIENT`로 표시한다.
[결정](../adr/ADR-0054-제한-chunk-가져오기와-5만-장-운영.md),
[Windows 절차](../guides/catalog-operation.md).

## 5만 장 release 표본

고정 seed의 독립 작은 파일과 카메라·촬영일·ISO·렌즈·별점·플래그·라벨 분포를 사용했다. 파일 생성,
32장 chunk 등록, DB 재열기 뒤 질의를 구분했고 각 질의는 10회 반복했다.

| 구간 | 결과 |
|---|---:|
| 합성 파일 생성 | 1.170초 |
| 32장 `FULL` chunk 등록·초기 선별 | 24.901초 |
| 전체 첫/중간/끝 페이지 p95 | 22.821 / 61.209 / 102.581ms |
| 지원 조건·정렬 최악 p95 | 결과 없는 이름 검색 155.882ms |
| 파일명/촬영일/가져온 시각/별점 끝 페이지 p95 | 최대 103.418ms |
| Studio fixture 생성 | 22.887초 |
| Studio 500페이지 worker p95 | 96.622ms |
| 헤드리스 egui CPU 프레임 p95 | 0.453ms |
| 페이지 전체 RGBA 논리 텍스처 peak | 25MiB |

최초 고정 조건 SQL은 비활성 `OR` 매개변수 때문에 전체 중간/끝 p95 608.590/702.881ms, 결과 없는
검색 262.031ms로 실패했다. 활성 조건만 SQL에 넣은 뒤에도 별점 정렬이 경로 tie 때문에
332.384ms였다. nullable 정렬 키와 안정 ID의 양방향 인덱스를 사용한 최종 표본이 모두 200ms
안쪽이어서 workspace 형식까지 바꾸는 cursor/keyset 페이지는 도입하지 않았다. 실패 표본과 보류
조건은 [연구 과제](../research/research-agenda.md#44-5만-장-제한-가져오기장시간-운용-2026-09-09)에
남겼다.

## 저장·재개·경합

- 최대 32장만 한 `FULL` 트랜잭션에서 사진·초기 편집/선별/XMP 상태를 함께 커밋한다. 입력 파일
  오류는 사진별 결과로 분리하고 SQL 오류는 chunk를 롤백한다.
- Studio는 경로 manifest를 영속화하지 않고 폴더를 두 번 제한 순회한다. 취소 뒤 root와 처리 집계만
  복원하고 현재 파일 stamp를 다시 확인한다. 정상 완료만 체크포인트를 지운다.
- 같은 파일 재개는 사진 ID/revision을 유지하고 변경된 파일은 기존 행을 덮지 않는다. 실제 혼합 RAW
  13종도 chunk 등록·DB 재열기·재등록에서 ID와 초기 상태를 보존하는지 확인한다.
- 별도 reader/editor와 chunk writer를 겹쳐 최신 검색과 낙관적 revision 저장을 확인한다. SQLite WAL의
  짧은 writer 계약이며 동일 사진의 조용한 덮어쓰기를 허용한다는 뜻이 아니다.

## 장시간·자원 검사

30분 표본은 준비된 release 실행 파일을 직접 계측해 Cargo/rustc/link RSS와 분리한다. 5만 행 DB를
열어 처음/중간/끝 페이지를 반복하고 25 cycle마다 기존 사진 revision을 저장한다. WAL은 passive
checkpoint 뒤 busy와 남은 page peak를 기록한다. 이 하네스에는 Studio 네이티브 창, RAW decode,
썸네일 GPU 업로드와 전체 VRAM이 포함되지 않는다.

| 30분 직접 실행 결과 | 값 |
|---|---:|
| 반복 시간 / cycle / 질의 표본 | 1800.036초 / 9,615 / 28,845 |
| 처음·중간·끝 질의 p95 / 최악 | 104.700 / 142.554ms |
| passive WAL busy / pending | 0 / 0 pages |
| 최대 RSS / swap | 34,668KiB / 0 |

별도 Studio release 검사 실행 파일은 5만 장을 다시 만들고 500페이지를 왕복했으며 worker p95
99.888ms, egui CPU p95 0.461ms, 최대 RSS 64,648KiB였다. 전체 페이지 RGBA를 동시에 보관했다면
25MiB지만 화면 구성 뒤 가시 ID/revision 밖 텍스처를 해제하는 불변식을 검사한다. 이 역시 실제
GPU 할당량이 아니라 CPU fixture와 논리 텍스처 상한이다.

## 자동·실자원 검사

| 범위 | 결과 |
|---|---|
| 관련 등록·재개 | catalog 5개, Studio 발견 총수/진행/지표 3개 통과 |
| 기본 workspace | 512개 통과, 6개 명시 성능 검사 제외 · 13.14초 |
| LibRaw/Vulkan workspace | 578개 통과, 12개 명시 성능/화면 검사 제외 · 41.79초 |
| 실제 혼합 RAW | 13종 chunk 등록·DB 재열기·재등록 ID 보존 통과 |
| 실제 Vulkan 화면 | GTX 1070/Vulkan에서 진행/재개 각 4크기, 총 8개 통과 |
| 정적/플랫폼 | 기본/LibRaw clippy, fmt, core wasm32, Studio LibRaw release 통과 |

LibRaw/Vulkan 전체 검사의 첫 출력 연결은 끝부분과 종료 코드를 보존하지 못해 통과 근거로 사용하지
않았고, 같은 빌드 산출물을 다시 실행해 위 578개 결과와 종료 코드 0을 기록했다. GitHub Actions의
Linux/Windows CI는 정책에 따라 실행하지 않았다.

## 화면

GTX 1070/Vulkan에서 5만 장 진행 상태와 중단 뒤 재개 상태를 1440×900 100% 및 800×600
100/150/200%로 렌더한다. 최소 창에서는 전체/남은 수, 부분 실패와 취소·재개 행동이 기본
검색·정렬·페이지 행동과 함께 도달 가능해야 한다.

![5만 장 복합 탐색 최소 창 200%](../images/catalog-operation/library-scale-800x600-2.png)

![중단 가져오기 재개 1440×900](../images/catalog-operation/library-resume-1440x900-1.png)

## 남은 판정

실제 5만 RAW 총 바이트와 가져오기 처리량, Windows NTFS의 SSD/HDD·외장 장치, D3D12 네이티브
프레임·입력·DPI, 30분 RAM/VRAM·캐시와 두 실행 경합은
[오너 #35](../OWNER-ACTIONS.md#35-로드맵-27-windows-5만-장-카탈로그장시간-운용)에 남긴다.
Linux 합성/헤드리스 결과와 Windows 오너 판정은 하나의 통과로 합치지 않는다.
