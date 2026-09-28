# ADR-0148: 출력 색공간(Display P3·Adobe RGB)과 ICC 생성

날짜: 2026-09-28 · 상태: 채택 · 관련: [ADR-0136](ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md), [roadmap_132](../roadmaps/roadmap_132.md) G3

## 배경

현상은 선형 sRGB(D65)로 계산하고 끝에서 sRGB 색역으로 맞춘(`fit_to_gamut`) 뒤 sRGB 전달 함수를 건다. 출력은 sRGB뿐이었다.
Lightroom 내보내기는 sRGB·Display P3·Adobe RGB(1998)·ProPhoto RGB를 고른다. sRGB로 잘린 결과를 다른 공간으로 다시 싸기만 하면 넓은 색역의 이점이 없다.

## 결정

1. **core `output_space::OutputSpace`**: sRGB·Display P3·Adobe RGB. 원색 xy와 D65 백색에서 행렬을 계산하고(선형 sRGB → 목표), 전달 함수(sRGB 곡선 / 감마 563/256)와 ICC v2 디스플레이 프로파일(행렬·TRC, Bradford D50 적응, sRGB 곡선은 1024점 `curv`)을 만든다. 외부 프로파일 파일을 두지 않는다.
2. **셰이더**: 유니폼 끝에 `output`(행렬 3행 + 켜짐·감마 표시)을 붙인다. 목표 휘도는 sRGB에서 먼저 구하고, 켜져 있으면 **색역 맞춤 앞에서** 목표 원색으로 옮긴다. 백색이 같아 휘도·회색 혼합 대상은 그대로다. 마지막 부호화는 `encode_output`이 공간의 전달 함수를 고른다. 선형(TIFF) 경로는 원색만 옮기고 CPU가 공간의 전달 함수로 16비트 양자화한다.
3. **화면·썸네일·미리 보기는 항상 sRGB**다(`DevelopParams::from_edit`의 기본값). 내보내기만 `export::Options.color_space`(serde 기본 sRGB)로 바꾼다.
4. **파일 표시**: sRGB는 이전과 같다(JPEG EXIF ColorSpace=1, PNG `sRGB` 청크, TIFF 기존 sRGB ICC). 다른 공간은 JPEG APP2 ICC + EXIF ColorSpace=0xFFFF(Uncalibrated), PNG `iCCP`(sRGB 청크 없음), TIFF ICC 태그에 생성한 프로파일을 넣는다.

## 검토한 대안

- **sRGB 결과를 CPU에서 목표 공간으로 변환**: 이미 잘린 색이라 넓은 색역을 얻지 못한다.
- **ProPhoto RGB 포함**: 8비트에서 계조가 부족하고 원색이 가시 영역 밖이라 색역 맞춤 식(회색 쪽 혼합)의 의미가 달라진다. 16비트 TIFF 전용으로 나중에 검토한다.
- **표준 ICC 파일 동봉**: Display P3·Adobe RGB 프로파일의 재배포 조건 확인이 필요하다. 행렬·TRC 프로파일은 규격대로 생성할 수 있다.

## 예상되는 결과

- 편집 형식·DB 변경은 없다. 작업 공간·프리셋 JSON에 `color_space`가 더해지며 이전 빌드는 모르는 칸을 버린다(sRGB로 내보낸다).
- 축소·출력 선명화는 8비트 코드 값을 sRGB 곡선으로 풀어 계산한다. Adobe RGB에서는 경계 화소가 1~2 코드 값 다를 수 있다(연구 과제에 기록).
- 색 관리가 없는 프로그램은 P3·Adobe RGB 파일을 sRGB로 보여 색이 옅어 보인다. 대화상자 도움말에 적었다.
