# 자유 곡선·그레이딩·마스크 검증

2026-09-20 Linux / GTX1070 Vulkan. 후속 브랜치이며 Windows 미실행.

- 111: 코어 색 기준3검사, PED7 손상/왕복, 최대101개 저장 이력/XMP/재시작/백업,
  정밀/프리셋/이력 검사를 추가했다. 실제 GPU CPU대조·타일·해제 항등 통과.
- 111 통합: 종속 photo-raw/libraw 전체 workspace 통과(앱 libraw 분기 제외)(로그 `target/task-timing/roadmap-111-115/libraw-111-2.log`).
  기본 clippy 통과. 색 보정 미사용 기존 GPU109검사 통과.
- 112: 마스크 기준2검사, CPU/GPU·타일 경계1검사, 최대 마스크 포함101개 저널 복구,
  정밀 묶음과EXIF8종/자르기/수평 좌표2개 studio검사 통과. 기본 clippy 통과.
- 최종 `--features libraw` 전체 workspace 통과: 앱 자체 LibRaw 경로 포함(202.45초). 두 clippy/fmt/core wasm 통과.
- Sony/DJI/합성60MP의4슬롯×16선분·색 편집 PNG/JPEG/TIFF 출력과 XMP 픽셀/PNG/JPEG 파일 대조 통과.
  debug 반복 출력 포함9.708/11.378/30.352초, 프로세스 최대RSS1,753,932KiB. UI/전체VRAM 성능 보증은 아니다.
- Windows 포인터/IME/DPI는 아직 미검증.
  새 작업 색공간의 품질 우위나 E2c 통과로 해석하지 않는다.

실패와 수정: XMP owned parser의 새 필드 길이를 추가했다. 기존 프리셋 버전2 거부 검사는
새 확장이 있을 때만v2가 정규형이 되도록 보완했다. Rust as_chunks 전환의 역참조 빌드
오류를 수정했다. 수정 뒤 해당 검사/빌드를 재실행했다.

추가 egui 실제 이벤트 검사2개: 100/150/200%의 첫 선분·Escape 복원, 사진 전환 시
눌린 포인터 차단을 통과했다. UI 수정 후 기본studio459개와 추가 사진전환 검사,
두 구성clippy를 통과했다. 새 예제의 참조 테스트도 통과했다.
첫 선분이 드래그 판정 시점부터 시작되던 문제를 press_origin으로 수정했다. DPI 시험의
set_pixels_per_point는 다음 프레임 zoom 변경을 유발하므로 실제 native_pixels_per_point
입력으로 고쳤다. 이를 Windows 실기 통과로 해석하지 않는다.
[sRGB/BT.2020 비교와 미채택 근거](working-color-space-comparison.md). [Windows 절차](../guides/color-masks.md).

## 108~116 잔여 요청 후속

마스크 명시 복사·사전 설정/이동v3·작업 공간v9·일괄 변경/이력을 추가했다.
[검증·실제 RAW/60MP 출력](roadmap-108-116-followup.md),
[복사 계약](../adr/ADR-0106-정규화-마스크-명시-복사와-사전-설정.md).
앞선 타사진 복사 미지원은 당시 기록이며 현재는 원본 정규화 좌표의 전체 교체를 지원한다.
