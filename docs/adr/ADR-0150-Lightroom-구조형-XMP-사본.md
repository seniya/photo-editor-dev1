# ADR-0150: Lightroom 구조형 XMP 사본(점 제거·선형/방사 마스크·변형)

날짜: 2026-10-02 · 상태: 채택 · 관련: [ADR-0136](ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md), [roadmap_132](../roadmaps/roadmap_132.md) G9

## 배경

사이드카에는 정본 `pdev:` 값과 함께 Lightroom 이름·척도의 단순 `crs:` 사본(노출·톤·HSL·효과·자르기)을 쓴다.
점 제거·마스크·변형은 `pdev:`에만 있어 Lightroom이 열면 아무 일도 없었던 것처럼 보였다.
Lightroom의 점 제거·마스크는 `rdf:Seq` 구조 값이고, 카탈로그 병합기는 소유 속성에 구조가 있으면 보존을 위해 거부했다.

## 결정

1. **변형**: `crs:PerspectiveVertical`(부호 반대, ×100)·`PerspectiveHorizontal`·`PerspectiveAspect`(×100)·`PerspectiveScale`(50~150)을 단순 사본 표에 더한다.
2. **점 제거**: 레거시 `crs:RetouchInfo`(`centerX = …, radius = …, sourceX = …, spotType = heal|clone`)로 쓴다. 페더·불투명도는 옮기지 않는다.
3. **선형·방사 마스크**: 레거시 `crs:GradientBasedCorrections`(`ZeroX/Y`·`FullX/Y`)·`crs:CircularGradientBasedCorrections`(둘레 사각형 `Top/Left/Bottom/Right` = 중심 ± 반지름, `Feather` 0~100, `Flipped`)로 쓴다.
   보정 값은 강도(`CorrectionAmount`), 노출(`LocalExposure2012` = EV/4), 로컬 Basic(−1~1 그대로, 대비는 기울기 → Lightroom 대비 척도)이다. 브러시·래스터 마스크와 빨강·파랑 EV는 옮기지 않는다.
4. 좌표는 우리 값(활성 영역·센서 방향 정규 좌표)을 그대로 쓴다.
5. **읽기**: `pdev:` 값이 없는 Lightroom 사이드카에서만 위 값을 가져온다. 속성 형태(`<rdf:li crs:What="Mask/Gradient" crs:ZeroX="…"/>`)만 읽는다. 마스크는 8개까지(두 묶음), 점은 16개까지다.
6. **병합기**: 구조형 세 태그를 원문 구조째 소유한다. crs·rdf 네임스페이스만 있으면 고정 접두사로 다시 써서 읽고, 병합할 때 지우고 우리 구조(로컬 네임스페이스 선언)를 넣는다.
   다른 네임스페이스가 섞인 구조는 소유하지 않고 그대로 두며 그 태그는 쓰지 않는다(중복 방지).

## 검토한 대안

- **최신 형식(`crs:RetouchAreas`·`crs:MaskGroupBasedCorrections`)**: Lightroom Classic 11+의 실제 형식이지만 공개 규격이 없고 구조가 깊다. 레거시 형식은 실제 사이드카 샘플로 모양을 확인했고 Lightroom이 이전 사이드카를 읽으므로 먼저 택했다.
- **구조 값을 병합기에서 계속 거부**: Lightroom 사이드카에 점 제거가 있으면 가져오기 자체가 보류되므로 사본을 쓸 수 없다.
- **`tiff:Orientation` 함께 쓰기**: 사이드카에는 파일 방향 ∘ 사용자 방향이 들어가야 하는데 병합 시점(카탈로그)에 파일 방향이 없다. 미룬다.

## 예상되는 결과

- 편집 형식·DB 변경은 없다. 사이드카에 태그가 더해진다. 이전 빌드는 새 crs 태그를 모르고 무시한다.
- 확인하지 못한 가정: 원근 수직 부호, `Flipped=True`가 안쪽 적용, 점 반지름 단위(우리는 짧은 변 대비), 좌표가 방향 적용 전 공간인지. Lightroom에서 열어 확인한다(오너 확인 4.22).
- 이전에 소유하지 않던 Lightroom의 점 제거·선형·방사 보정은 이제 가져와 우리 값이 되고, 우리가 저장하면 우리 사본으로 바뀐다. 브러시 보정(`PaintBasedCorrections`)과 최신 형식은 그대로 보존된다.
