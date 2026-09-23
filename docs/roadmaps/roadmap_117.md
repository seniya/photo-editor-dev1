# Roadmap 117 — 오너 입력 없이 진행 가능한 잔여 개발 (A1~A5)

> 작성: 2026-09-23 · 상태: A1~A4 개발·Linux 검증 / A5 저장 기반만 구현(후속 [118](roadmap_118.md)에서 편집·GPU·UI 연결)
> 상위: [107](roadmap_107.md) · 근거: [108~116 잔여 표](../validation/roadmap-108-116-followup.md)

## 배경

2026-09-23 오너가 108~116의 잔여 가운데 **외부 자료·정책 없이 지금 개발할 수 있는 항목**을
진행하라고 요청했다. 잔여를 분류해 다섯 항목을 골랐다. Sony 실패 표본·E2c 기준값·
Windows 결과·배포 정책이 필요한 항목은 이 로드맵에 넣지 않는다.

| 단계 | 작업 | 완료 기준 |
|---|---|---|
| A1 손실 DNG | sudo 없이 libjpeg를 vendor에 빌드, LibRaw `jpeg=on`, 실제 손실 DNG 회귀 | capabilities `0xd0`, 실제 Adobe 손실 DNG 해독·현상, 미포함 빌드는 오류 거부 |
| A2 SIGSEGV | 병렬 검사 SIGSEGV의 스택 확보·재현·수정 | 코어 덤프 스택, 재현 검사, 수정 후 반복 통과 |
| A3 NR 성능 | 노이즈 감소 활성 현상의 병목 분리·개선 | 단계별 기준선, 같은 픽셀·메모리 상한 유지, 개선 수치 |
| A4 자원 회계 | 상주 예산 밖에 있던 UI 텍스처·JPEG 해독·드라이버/RSS를 회계/관측에 연결 | 종류별 원장, 거절 계약, 진단의 RSS·할당기 대조 |
| A5 래스터 마스크 | 자유 브러시·모델 경계를 담을 저장 기반 | 결정적 코덱·내용 주소 저장·DB 이행·무결성·백업 |

## 결과

- **A1** — [ADR-0109](../adr/ADR-0109-sudo-없는-libjpeg-빌드와-손실-DNG-검증.md). `scripts/build-libjpeg.sh`가
  libjpeg-turbo 3.1.2를 정적으로 설치하고 `build-libraw.sh`가 이를 찾아 LibRaw를 `jpeg=on`으로 빌드한다.
  raw.pixls.us의 Adobe DNG Converter 손실/무손실 DNG 한 쌍을 코퍼스에 추가했다. 손실판은 5760×3840
  색 분리 데이터로 해독되며(402.6ms), 무손실판과 같은 장면으로 현상된다. Windows 소스 컴파일 경로는
  아직 libjpeg를 링크하지 않으며, 그 빌드에서 검사는 손실 DNG를 오류로 거부하는지 확인한다.
- **A2** — [ADR-0110](../adr/ADR-0110-GPU-컨텍스트-수명-직렬화.md). 2026-09-20 코어 덤프에서
  `vkCreateInstance`와 `vkEnumerateInstanceExtensionProperties`의 동시 호출 경합(null 함수 포인터)을
  확인했다. 재현 검사는 동시 해제 교착도 드러냈다. `GpuContext` 생성·해제를 프로세스 전역 락으로
  직렬화했다. 수정 전 19회째 교착, 수정 후 30/30 통과.
- **A3** — [ADR-0111](../adr/ADR-0111-디테일-작업-영역의-묶음-완료-대기.md). 20MP·1/5 미리보기 기준
  전체 재계산 p50 109.3→74.3ms, 노이즈만 변경 22.2→13.7ms, 톤만 변경 4.3→1.8ms. 실제 사진 warm p50은 Sony 45.8→26.9ms, DJI 171.6→135.2ms. 픽셀·384MiB 상한·
  축출 우선순위·실패 결과 비공개 계약 유지. 원본 해상도 연산 자체(약 73ms)는 남는다.
- **A4** — [ADR-0112](../adr/ADR-0112-종류별-상주-원장과-프로세스-메모리-관측.md). 상주 예산을
  sensor/gpu/export/ui_texture로 나눠 세고, 라이브러리 썸네일·프리뷰 텍스처를 예약하며, 임베디드 JPEG
  해독을 임시 예산에 넣었다. 작은 요청(≤64MiB)은 합계 128MiB 차선에서 큰 센서 해독을 앞지른다. 진단 저장에 RSS(Linux)·wgpu 할당기 보고와 원장 차이를 적는다.
- **A5** — [ADR-0113](../adr/ADR-0113-래스터-마스크-내용-주소-저장소.md). `photo_core::raster_mask`
  (4096² 상한, 결정적 PackBits, 쌍선형 CPU 표본화)와 DB v8 `mask_rasters`(SHA-256 주소, 읽기마다 검증,
  전체 무결성 검사·백업 포함)를 추가했다. 편집 명세 참조·GPU 표본화·브러시 UI는 **미구현**이다.

## 남은 것

- A1: Windows 소스 컴파일 경로의 libjpeg 링크, 손실 DNG의 Windows 확인.
- A2: 컨텍스트보다 오래 사는 GPU 자원이 마지막 참조를 쥔 경우의 해제는 락 밖이다. 드라이버 수정 여부는 미확인.
- A3: 인터랙티브 NR 16ms는 여전히 미달이다. 미리보기 해상도 NR(출력과 다른 결과)은 품질 계약 변경이라 보류.
- A4: Windows RSS 관측, Vulkan 할당기 보고(wgpu 27 Vulkan은 미보고), 드라이버 메모리의 입장 제한은 불가.
- A5: EditSpec 슬롯 참조(PED/XMP/저널 버전), GPU R8 텍스처 표본화, 브러시 입력·이력, 참조 기반 정리.

## 검증

[검증 기록](../validation/roadmap-117-dev-residuals.md). CI·대체 runner는 사용하지 않았다. Windows 판정은 없다.
