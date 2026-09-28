//! 논파괴 편집 명세(edit spec).
//!
//! 원본 픽셀은 절대 변경하지 않고 "무엇을 어떻게 바꿀지"만 값으로 기술한다는 것이
//! 이 프로젝트의 확정된 원칙이다(project.md §4.3). 이 모듈은 그 명세의 최소 형태를
//! 정의한다.
//!
//! 노출·톤·HSL·카메라 곡선·상대 WB·구도·렌즈·노이즈 감소·선명화를 담는다. 표시 배율과 팬은 편집에 포함하지 않는다.
//! 컬러 그레이딩·마스크 등은 각각 이후 과제이며, 이 구조체를 확장하는 방식으로 추가한다.
//!
//! 명세를 파일로 남기는 형식은 [`crate::xmp`]가 담당한다.

/// 노출 보정의 하한값 (EV).
pub const EXPOSURE_EV_MIN: f32 = -5.0;

/// 노출 보정의 상한값 (EV).
pub const EXPOSURE_EV_MAX: f32 = 5.0;

/// 대비(톤 곡선 기울기)의 하한값.
///
/// 0 이하는 계조를 한 점으로 접거나 뒤집으므로 허용하지 않는다. 0.2는 매우 평평한
/// 곡선이며 실용적 하한이다.
pub const CONTRAST_MIN: f32 = 0.2;

/// 대비의 상한값.
///
/// 3.0은 매우 강한 S자 곡선이다. 그 이상은 계조가 뭉개져 쓸 수 없다.
pub const CONTRAST_MAX: f32 = 3.0;

/// 대비의 중립값. 이 값에서 톤 곡선이 항등이 된다 (ADR-0007 D2).
pub const CONTRAST_NEUTRAL: f32 = 1.0;

/// 섀도·하이라이트 보정의 절댓값 상한.
///
/// 셰이더의 영역 가중 보정이 이 범위를 전제로 단조성을 보장한다 — 계수 상한을 넘으면
/// 계조가 뒤집힐 수 있다.
pub const REGION_ADJUST_LIMIT: f32 = 1.0;

/// 색상 밴드 수. 60도 간격으로 RGB 원색과 보색에 하나씩이다.
pub const HSL_BANDS: usize = 6;

/// 색상 회전의 절댓값 상한 (회전 수). 0.25는 90도다.
///
/// 그 이상 돌리면 색이 다른 밴드로 넘어가 조절의 의미가 사라진다 — 붉은 것을 파랗게
/// 만드는 것은 색 보정이 아니라 다른 작업이다.
pub const HSL_HUE_LIMIT: f32 = 0.25;

/// 채도·휘도 조절의 절댓값 상한. 1.0이면 두 배 또는 0배다.
pub const HSL_GAIN_LIMIT: f32 = 1.0;

/// 블랙 포인트의 상한 (선형).
///
/// 0.5는 중간 회색보다 훨씬 밝다. 그 이상을 검정으로 보내면 사진의 절반 이상이
/// 사라지므로 조절이 아니라 파괴다.
pub const BLACK_POINT_MAX: f32 = 0.5;

/// 화이트 포인트의 하한과 상한 (선형).
///
/// 하한 0.1 아래는 거의 모든 것이 흰색으로 잘린다. 상한 2.0은 화이트 레벨의 두 배까지
/// 담아 하이라이트를 눌러 내리는 쓰임이다.
pub const WHITE_POINT_MIN: f32 = 0.1;
/// 화이트 포인트의 상한. [`WHITE_POINT_MIN`] 참고.
pub const WHITE_POINT_MAX: f32 = 2.0;

/// 하이라이트 여유의 중립값. 이 값에서 여유 처리가 항등이 된다.
///
/// `f(y) = y(1 + y/H²)/(1 + y)`에서 `H = 1`이면 `f(y) = y`로 **대수적으로 정확히
/// 항등**이다. 근사가 아니므로 기본값에서 결과가 한 비트도 바뀌지 않는다.
pub const HEADROOM_NEUTRAL: f32 = 1.0;

/// 하이라이트 여유의 상한.
///
/// 4.0은 2스톱이다. 실측에서 0.5스톱(1.41)이면 포화 구역의 밝기 순서가 순위 상관
/// 0.995로 되살아나고 그 이상은 압축만 늘어난다 — 여유 4.0에서 0.988로 오히려
/// 조금 낮았다(`apps/highlightcheck`). 그래도 상한을 여유 있게 두는 이유는 강한
/// 필름 룩처럼 의도적으로 눌러 담는 쓰임이 있기 때문이다.
pub const HEADROOM_MAX: f32 = 4.0;

/// 저장 대비 기울기를 Lightroom 대비(−100~+100)로 보인다. 1.0이 0, 3.0이 +100, 0.2가 −100이다.
pub fn contrast_to_lightroom(contrast: f32) -> f32 {
    let value = contrast.max(1e-6);
    if value >= 1.0 {
        100.0 * value.ln() / 3.0f32.ln()
    } else {
        100.0 * value.ln() / 5.0f32.ln()
    }
}

/// Lightroom 대비(−100~+100)를 저장 대비 기울기로 되돌린다.
pub fn contrast_from_lightroom(value: f32) -> f32 {
    if value >= 0.0 {
        3.0f32.powf(value / 100.0)
    } else {
        5.0f32.powf(value / 100.0)
    }
}

/// 한 장의 사진에 적용할 편집 명세.
///
/// 이 구조체 자체는 픽셀을 알지 못한다. 렌더링 계층(`photo-gpu`)이 이 값을 읽어
/// 파이프라인 파라미터로 변환한다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditSpec {
    /// Lightroom Basic 확장 값(흰색·검정 계열, 외관). 모두 0이면 이전 형식 그대로다.
    basic: crate::basic::Basic,
    /// 편집 확장 층(주황·보라 밴드, 파라메트릭 곡선). 모두 0이면 이전 형식 그대로다.
    extension: crate::extension::Extension,
    /// 마스크별 로컬 Basic 세트. 모두 0이면 이전 형식 그대로다.
    mask_locals: crate::mask_locals::MaskLocals,
    /// 점 제거. 비어 있으면 이전 형식 그대로다.
    spots: crate::spots::Spots,
    /// 두 번째 마스크 묶음(마스크 5~8, roadmap_132 G2). 래스터 마스크는 쓰지 않는다.
    extra_masks: crate::masks::Masks,
    /// 두 번째 묶음의 로컬 Basic·범위 값.
    extra_mask_locals: crate::mask_locals::MaskLocals,
    /// 원본 좌표의 제한 비파괴 마스크.
    masks: crate::masks::Masks,
    /// 후속 렌더 v2의 자유 곡선과 영역별 그레이딩.
    color_edit: crate::color_edit::ColorEdit,
    /// 전체 사진 기준 수동 렌즈 보정.
    lens: crate::lens::Lens,
    /// 원본 공간의 수동 노이즈 감소.
    denoise: crate::denoise::Denoise,
    /// 노이즈 감소 뒤의 수동 선명화.
    sharpen: crate::sharpen::Sharpen,
    /// 선택한 카메라 참조 곡선. 없음은 기존 중립 현상이다.
    camera_look: Option<crate::camera_look::CameraLook>,
    /// 따뜻함·색조·정규화 자르기 사각형·수평 각도.
    adjustments: [f32; 7],
    /// 노출 보정량 (EV, exposure value). 0.0이 원본 그대로를 뜻한다.
    exposure_ev: f32,
    /// 톤 곡선의 로그 공간 기울기. 1.0에서 곡선이 항등이다 (ADR-0007 D2).
    contrast: f32,
    /// 섀도 보정 (−1 ~ +1). 0이 중립이다.
    shadows: f32,
    /// 하이라이트 보정 (−1 ~ +1). 0이 중립이다.
    highlights: f32,
    /// 색상 밴드별 조절. `[색상 회전, 채도, 휘도]`가 여섯 밴드분이다.
    ///
    /// 밴드는 60도 간격으로 적 · 황 · 녹 · 청록 · 청 · 자홍 순이다. 60도로 고르게
    /// 두는 이유는 가중치의 합이 정확히 1이 되는 창을 쓸 수 있기 때문이다 — 폭이
    /// 다르면 모든 밴드를 같은 값으로 두어도 색이 미묘하게 변한다.
    ///
    /// 색상 회전은 **회전 수**다(1.0이 한 바퀴). 채도와 휘도는 배율의 증분이라 0이
    /// 1배를 뜻한다. 모두 0이면 정확히 항등이다.
    hsl: [[f32; 3]; HSL_BANDS],
    /// 입력의 어느 밝기를 검정으로 볼지 (선형). 0이 중립이다.
    ///
    /// 이보다 어두운 것은 **검정으로 잘린다.** 톤 곡선이 계조를 재배치하는 것과 달리
    /// 이쪽은 범위를 잘라내며, 잘린 정보는 돌아오지 않는다.
    black_point: f32,
    /// 입력의 어느 밝기를 흰색으로 볼지 (선형). 1.0이 중립이다.
    white_point: f32,
    /// 화이트 레벨을 넘는 밝기를 담을 여유. 1.0이 중립(여유 없음)이다.
    ///
    /// **왜 별도의 값인가.** `highlights`는 이미 표현 범위 안에 있는 밝은 부분을
    /// 재배치하는 조절이다. 화이트를 넘은 값에는 손이 닿지 않는다 — 실측에서
    /// `highlights = -1.0`으로 끝까지 내려도 포화 구역이 여전히 완전히 평탄했다.
    ///
    /// 1.0 위쪽을 보여주려면 **화이트를 1 아래로 내려야** 한다. `f(1) = 1`을 지키면서
    /// 1보다 큰 입력을 구분해 보여주는 단조 함수는 존재할 수 없기 때문이다. 그것은
    /// 재배치가 아니라 매핑 범위의 변경이므로 값을 따로 둔다.
    highlight_headroom: f32,
}

impl EditSpec {
    /// Lightroom Basic 확장 값(흰색·검정 계열, 외관)을 반환한다.
    pub fn basic(&self) -> crate::basic::Basic {
        self.basic
    }

    /// 검증된 Basic 확장 값을 원자 교체한다.
    pub fn set_basic(&mut self, value: crate::basic::Basic) {
        self.basic = value;
    }

    /// 안내 영상(국소 대비·안개 제거)이 필요한가. 전역 값이나 마스크 로컬 값 어느 쪽이든 쓰면 참이다.
    pub fn needs_guide(&self) -> bool {
        self.basic.needs_guide()
            || (!self.masks.is_empty() && self.mask_locals.needs_guide())
            || (!self.extra_masks.is_empty() && self.extra_mask_locals.needs_guide())
    }

    /// 두 번째 마스크 묶음(5~8).
    pub fn extra_masks(&self) -> crate::masks::Masks {
        self.extra_masks
    }

    /// 두 번째 묶음의 로컬 값.
    pub fn extra_mask_locals(&self) -> crate::mask_locals::MaskLocals {
        self.extra_mask_locals
    }

    /// 두 번째 묶음을 교체한다. 래스터 마스크가 있으면 거부하고 거짓을 돌려준다.
    pub fn set_extra_masks(
        &mut self,
        masks: crate::masks::Masks,
        locals: crate::mask_locals::MaskLocals,
    ) -> bool {
        if masks.has_raster() {
            return false;
        }
        self.extra_masks = masks;
        self.extra_mask_locals = locals;
        true
    }

    /// 첫 묶음(1~4)과 두 번째 묶음(5~8)을 맞바꾼다. 편집기는 묶음을 바꿔 끼운 뒤 같은 코드로 고친다.
    pub fn swap_mask_bank(&mut self) {
        std::mem::swap(&mut self.masks, &mut self.extra_masks);
        std::mem::swap(&mut self.mask_locals, &mut self.extra_mask_locals);
    }

    /// 점 제거 목록.
    pub fn spots(&self) -> crate::spots::Spots {
        self.spots
    }

    /// 검증된 점 목록을 원자 교체한다.
    pub fn set_spots(&mut self, value: crate::spots::Spots) {
        self.spots = value;
    }

    /// 마스크별 로컬 Basic 세트.
    pub fn mask_locals(&self) -> crate::mask_locals::MaskLocals {
        self.mask_locals
    }

    /// 검증된 마스크별 로컬 값을 원자 교체한다.
    pub fn set_mask_locals(&mut self, value: crate::mask_locals::MaskLocals) {
        self.mask_locals = value;
    }

    /// 편집 확장 층 값(주황·보라 밴드, 파라메트릭 곡선).
    pub fn extension(&self) -> crate::extension::Extension {
        self.extension
    }

    /// 검증된 확장 층 값을 원자 교체한다.
    pub fn set_extension(&mut self, value: crate::extension::Extension) {
        self.extension = value;
    }

    /// 사용자가 준 방향(90° 회전·뒤집기, roadmap_131 B8). 파일 방향 뒤에 적용한다.
    pub fn user_orientation(&self) -> crate::orientation::Orientation {
        crate::orientation::Orientation::from_libraw_flip(self.basic.orientation_code())
    }

    /// 파일 방향과 사용자 방향을 합성한 표시·출력 방향.
    pub fn oriented(
        &self,
        file: crate::orientation::Orientation,
    ) -> crate::orientation::Orientation {
        file.then(self.user_orientation())
    }

    /// 사용자 방향에 `step`(90° 회전·뒤집기)을 더한다. 자르기 사각형과 수평 각도도 같이 옮겨
    /// 보이는 구도가 그대로 돌아가게 한다. 마스크는 센서 좌표라 바꿀 필요가 없다.
    pub fn reorient(&mut self, step: crate::orientation::Orientation) {
        let mut a = self.adjustments;
        let p = step.forward([a[2], a[3]]);
        let q = step.forward([a[4], a[5]]);
        a[2] = p[0].min(q[0]);
        a[3] = p[1].min(q[1]);
        a[4] = p[0].max(q[0]);
        a[5] = p[1].max(q[1]);
        if step.is_reflection() {
            a[6] = -a[6];
        }
        // 부동소수 오차로 0~1을 살짝 벗어나지 않게 자른다(검증 실패로 구도가 사라지지 않도록).
        for v in &mut a[2..6] {
            *v = v.clamp(0.0, 1.0);
        }
        self.set_adjustments(a);
        let code = self.user_orientation().then(step).to_libraw_flip();
        self.basic.set_orientation_code(code);
    }

    /// 전체 마스크 명세를 반환한다.
    pub fn masks(&self) -> crate::masks::Masks {
        self.masks
    }
    /// 검증된 마스크 집합을 원자 교체한다.
    pub fn set_masks(&mut self, value: crate::masks::Masks) {
        self.masks = value;
    }

    /// 자유 곡선과 그레이딩 명세를 반환한다.
    pub fn color_edit(&self) -> crate::color_edit::ColorEdit {
        self.color_edit
    }
    /// 검증된 색 편집 명세를 원자 교체한다.
    pub fn set_color_edit(&mut self, value: crate::color_edit::ColorEdit) {
        self.color_edit = value;
    }
    /// 구형 편집은 v1, 새 색 편집은 명시적으로 v2 렌더를 사용한다.
    pub fn render_version(&self) -> u32 {
        if !self.masks.is_empty() {
            3
        } else if self.color_edit.is_identity() {
            1
        } else {
            2
        }
    }

    /// 아무 보정도 적용하지 않은 편집 명세를 만든다.
    ///
    /// 임포트 직후의 사진이 갖는 초기 상태이며, `Default`와 동일한 값을 돌려준다.
    pub fn neutral() -> Self {
        Self {
            basic: Default::default(),
            extension: Default::default(),
            mask_locals: Default::default(),
            spots: Default::default(),
            extra_masks: Default::default(),
            extra_mask_locals: Default::default(),
            masks: Default::default(),
            color_edit: Default::default(),
            lens: crate::lens::Lens::default(),
            denoise: Default::default(),
            sharpen: Default::default(),
            camera_look: None,
            adjustments: [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
            exposure_ev: 0.0,
            contrast: CONTRAST_NEUTRAL,
            shadows: 0.0,
            highlights: 0.0,
            hsl: [[0.0; 3]; HSL_BANDS],
            black_point: 0.0,
            white_point: 1.0,
            highlight_headroom: HEADROOM_NEUTRAL,
        }
    }

    /// 검증된 선명화 값을 반환한다.
    pub fn sharpen(&self) -> crate::sharpen::Sharpen {
        self.sharpen
    }
    /// 검증된 선명화 그룹을 원자 교체한다.
    pub fn set_sharpen(&mut self, value: crate::sharpen::Sharpen) {
        self.sharpen = value;
    }

    /// 검증된 노이즈 감소 값을 반환한다.
    pub fn denoise(&self) -> crate::denoise::Denoise {
        self.denoise
    }

    /// 검증된 노이즈 감소 그룹을 원자 교체한다.
    pub fn set_denoise(&mut self, value: crate::denoise::Denoise) {
        self.denoise = value;
    }

    /// 검증된 전체 렌즈 그룹을 반환한다.
    pub fn lens(&self) -> crate::lens::Lens {
        self.lens
    }

    /// 이미 원자 검증된 렌즈 그룹을 교체한다.
    pub fn set_lens(&mut self, lens: crate::lens::Lens) {
        self.lens = lens;
    }

    /// 버전 저장용 WB·구도 값을 반환한다.
    pub fn adjustments(&self) -> [f32; 7] {
        self.adjustments
    }

    /// 전체 확장 명세를 검증하며 잘못된 사각형을 부분 적용하지 않는다.
    pub fn set_adjustments(&mut self, values: [f32; 7]) -> bool {
        let [warmth, tint, left, top, right, bottom, angle] = values;
        if values.iter().any(|v| !v.is_finite())
            || !(-1.0..=1.0).contains(&warmth)
            || !(-1.0..=1.0).contains(&tint)
            || !(-45.0..=45.0).contains(&angle)
            || [left, top, right, bottom]
                .iter()
                .any(|v| !(0.0..=1.0).contains(v))
            || right - left < 0.01
            || bottom - top < 0.01
        {
            return false;
        }
        self.adjustments = values;
        true
    }

    /// 촬영 WB에 상대적인 조절을 안전한 범위로 설정한다.
    pub fn set_wb(&mut self, warmth: f32, tint: f32) {
        if warmth.is_finite() && tint.is_finite() {
            self.adjustments[0] = warmth.clamp(-1.0, 1.0);
            self.adjustments[1] = tint.clamp(-1.0, 1.0);
        }
    }

    /// 촬영 WB 적용 상태와 별도로 한 번 곱할 채널 승수다.
    pub fn wb_gains(&self) -> [f32; 4] {
        let [w, t, ..] = self.adjustments;
        [w.exp2(), (-t).exp2(), (-w).exp2(), (-t).exp2()]
    }

    /// 현재 노출 보정량(EV)을 반환한다.
    pub fn exposure_ev(&self) -> f32 {
        self.exposure_ev
    }

    /// 노출 보정량을 설정한다.
    ///
    /// 입력값은 [`EXPOSURE_EV_MIN`]~[`EXPOSURE_EV_MAX`] 범위로 클램프된다. UI 슬라이더가
    /// 범위를 벗어난 값을 보내더라도 렌더링 파이프라인이 비정상 파라미터를 받지 않도록
    /// 하기 위함이다. `NaN`은 무시하고 기존 값을 유지한다 — 슬라이더 드래그 중 발생한
    /// 계산 오류가 편집 상태를 오염시키는 것을 막는다.
    pub fn set_exposure_ev(&mut self, ev: f32) {
        if ev.is_nan() {
            return;
        }
        self.exposure_ev = ev.clamp(EXPOSURE_EV_MIN, EXPOSURE_EV_MAX);
    }

    /// 현재 대비(톤 곡선 기울기)를 반환한다.
    pub fn contrast(&self) -> f32 {
        self.contrast
    }

    /// 대비를 설정한다.
    ///
    /// [`CONTRAST_MIN`]~[`CONTRAST_MAX`] 범위로 클램프하고 `NaN`은 무시한다. 노출과
    /// 같은 이유다 — 슬라이더가 보낸 비정상 값이 편집 상태를 오염시키지 않게 한다.
    pub fn set_contrast(&mut self, contrast: f32) {
        if contrast.is_nan() {
            return;
        }
        self.contrast = contrast.clamp(CONTRAST_MIN, CONTRAST_MAX);
    }

    /// 섀도 보정량.
    pub fn shadows(&self) -> f32 {
        self.shadows
    }

    /// 하이라이트 보정량.
    pub fn highlights(&self) -> f32 {
        self.highlights
    }

    /// 색상 밴드별 조절.
    pub fn hsl(&self) -> [[f32; 3]; HSL_BANDS] {
        self.hsl
    }

    /// 한 밴드의 조절을 설정한다.
    ///
    /// 색상 회전은 [`HSL_HUE_LIMIT`], 채도·휘도는 [`HSL_GAIN_LIMIT`]으로 클램프하고
    /// `NaN`은 무시한다. 밴드 번호가 범위를 벗어나면 아무 일도 하지 않는다.
    pub fn set_hsl_band(&mut self, band: usize, hue: f32, saturation: f32, luminance: f32) {
        let Some(slot) = self.hsl.get_mut(band) else {
            return;
        };
        if hue.is_finite() {
            slot[0] = hue.clamp(-HSL_HUE_LIMIT, HSL_HUE_LIMIT);
        }
        if saturation.is_finite() {
            slot[1] = saturation.clamp(-HSL_GAIN_LIMIT, HSL_GAIN_LIMIT);
        }
        if luminance.is_finite() {
            slot[2] = luminance.clamp(-HSL_GAIN_LIMIT, HSL_GAIN_LIMIT);
        }
    }

    /// 블랙 포인트.
    pub fn black_point(&self) -> f32 {
        self.black_point
    }

    /// 화이트 포인트.
    pub fn white_point(&self) -> f32 {
        self.white_point
    }

    /// 블랙 포인트를 설정한다.
    ///
    /// 0~[`BLACK_POINT_MAX`]로 클램프하고 `NaN`은 무시한다. 화이트보다 높아지면
    /// 계조가 반전되므로 **화이트를 함께 밀어 올린다** — 두 값 중 하나만 검사하면
    /// 순서에 따라 뒤집힌 상태가 만들어진다.
    pub fn set_black_point(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.black_point = value.clamp(0.0, BLACK_POINT_MAX);
        if self.white_point <= self.black_point {
            self.white_point = (self.black_point + 0.05).min(WHITE_POINT_MAX);
        }
    }

    /// 화이트 포인트를 설정한다.
    ///
    /// [`WHITE_POINT_MIN`]~[`WHITE_POINT_MAX`]로 클램프하고 `NaN`은 무시한다.
    /// 블랙보다 낮아지면 블랙을 함께 내린다.
    pub fn set_white_point(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.white_point = value.clamp(WHITE_POINT_MIN, WHITE_POINT_MAX);
        if self.black_point >= self.white_point {
            self.black_point = (self.white_point - 0.05).max(0.0);
        }
    }

    /// 하이라이트 여유. 1.0이면 여유 없음(중립)이다.
    pub fn highlight_headroom(&self) -> f32 {
        self.highlight_headroom
    }

    /// 하이라이트 여유를 설정한다.
    ///
    /// [`HEADROOM_NEUTRAL`]~[`HEADROOM_MAX`] 범위로 클램프하고 `NaN`은 무시한다.
    /// 1.0 미만은 1.0이 된다 — 그 아래는 화이트를 1보다 크게 만들려는 요청이며
    /// 표현할 수 없다.
    pub fn set_highlight_headroom(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.highlight_headroom = value.clamp(HEADROOM_NEUTRAL, HEADROOM_MAX);
    }

    /// 섀도 보정을 설정한다. 범위로 클램프하고 `NaN`은 무시한다.
    pub fn set_shadows(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.shadows = value.clamp(-REGION_ADJUST_LIMIT, REGION_ADJUST_LIMIT);
    }

    /// 하이라이트 보정을 설정한다. 범위로 클램프하고 `NaN`은 무시한다.
    pub fn set_highlights(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.highlights = value.clamp(-REGION_ADJUST_LIMIT, REGION_ADJUST_LIMIT);
    }

    /// 원본과 동일한 결과를 내는 명세인지 판단한다.
    ///
    /// 참이면 렌더링 계층이 보정 단계를 건너뛸 수 있어, 임포트 직후 그리드를 그릴 때
    /// 불필요한 연산을 피할 수 있다.
    pub fn is_neutral(&self) -> bool {
        self.basic.is_identity()
            && self.extension.is_identity()
            && self.mask_locals.is_identity()
            && self.spots.is_empty()
            && self.extra_masks.is_empty()
            && self.extra_mask_locals.is_identity()
            && self.masks.is_empty()
            && self.color_edit.is_identity()
            && self.sharpen == crate::sharpen::Sharpen::default()
            && self.denoise == crate::denoise::Denoise::default()
            && self.lens == crate::lens::Lens::default()
            && self.adjustments == Self::neutral().adjustments
            && self.camera_look.is_none()
            && self.exposure_ev == 0.0
            && self.contrast == CONTRAST_NEUTRAL
            && self.shadows == 0.0
            && self.highlights == 0.0
            && self.highlight_headroom == HEADROOM_NEUTRAL
            && self.hsl.iter().flatten().all(|v| *v == 0.0)
            && self.black_point == 0.0
            && self.white_point == 1.0
    }

    /// 장면별 카메라 색감 근사 곡선을 반환한다.
    pub fn camera_look(&self) -> Option<crate::camera_look::CameraLook> {
        self.camera_look
    }

    /// 다른 사용자 보정값을 유지하며 카메라 색감만 선택하거나 해제한다.
    pub fn set_camera_look(&mut self, look: Option<crate::camera_look::CameraLook>) {
        self.camera_look = look;
    }
}

impl Default for EditSpec {
    /// 보정 없는 상태를 기본값으로 삼는다.
    fn default() -> Self {
        Self::neutral()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 블랙·화이트 포인트는 기본이 중립이어야 한다.
    #[test]
    fn levels_are_neutral_by_default() {
        let spec = EditSpec::neutral();
        assert_eq!(spec.black_point(), 0.0);
        assert_eq!(spec.white_point(), 1.0);
        assert!(spec.is_neutral());
    }

    /// 블랙을 화이트 위로 올리면 **화이트가 밀려 올라가야** 한다.
    ///
    /// 두 값이 뒤집히면 `(y − black) / (white − black)`의 분모가 음수가 되어 계조가
    /// 반전된다. 한쪽만 검사하면 설정 순서에 따라 뒤집힌 상태가 만들어진다.
    #[test]
    fn raising_black_pushes_white_up() {
        let mut spec = EditSpec::neutral();
        spec.set_white_point(0.3);
        spec.set_black_point(0.5);
        assert!(
            spec.white_point() > spec.black_point(),
            "뒤집혔다: {} / {}",
            spec.black_point(),
            spec.white_point()
        );
    }

    /// 화이트를 블랙 아래로 내리면 **블랙이 밀려 내려가야** 한다.
    #[test]
    fn lowering_white_pushes_black_down() {
        let mut spec = EditSpec::neutral();
        spec.set_black_point(0.4);
        spec.set_white_point(0.2);
        assert!(
            spec.white_point() > spec.black_point(),
            "뒤집혔다: {} / {}",
            spec.black_point(),
            spec.white_point()
        );
    }

    /// 범위를 벗어난 값은 클램프하고 `NaN`은 무시해야 한다.
    #[test]
    fn levels_clamp_and_ignore_nan() {
        let mut spec = EditSpec::neutral();
        spec.set_black_point(10.0);
        assert_eq!(spec.black_point(), BLACK_POINT_MAX);
        spec.set_white_point(-5.0);
        assert_eq!(spec.white_point(), WHITE_POINT_MIN);
        spec.set_white_point(100.0);
        assert_eq!(spec.white_point(), WHITE_POINT_MAX);

        let before = (spec.black_point(), spec.white_point());
        spec.set_black_point(f32::NAN);
        spec.set_white_point(f32::NAN);
        assert_eq!((spec.black_point(), spec.white_point()), before);
    }

    /// 색상 밴드는 기본이 중립이어야 한다.
    #[test]
    fn hsl_is_neutral_by_default() {
        let spec = EditSpec::neutral();
        assert_eq!(spec.hsl(), [[0.0; 3]; HSL_BANDS]);
        assert!(spec.is_neutral());
    }

    /// 밴드 하나만 건드려도 중립이 아니어야 한다.
    #[test]
    fn touching_one_hsl_band_breaks_neutrality() {
        let mut spec = EditSpec::neutral();
        spec.set_hsl_band(3, 0.0, 0.2, 0.0);
        assert!(!spec.is_neutral());
        assert_eq!(spec.hsl()[3][1], 0.2);
        // 다른 밴드는 그대로여야 한다.
        assert_eq!(spec.hsl()[0], [0.0; 3]);
    }

    /// 범위 밖 밴드 번호는 아무 일도 하지 않아야 한다.
    #[test]
    fn out_of_range_hsl_band_is_ignored() {
        let mut spec = EditSpec::neutral();
        spec.set_hsl_band(HSL_BANDS, 0.1, 0.1, 0.1);
        assert!(spec.is_neutral());
    }

    /// 색상 회전과 이득은 각자의 상한으로 클램프해야 한다.
    #[test]
    fn hsl_clamps_to_its_limits() {
        let mut spec = EditSpec::neutral();
        spec.set_hsl_band(0, 10.0, 10.0, -10.0);
        assert_eq!(spec.hsl()[0][0], HSL_HUE_LIMIT);
        assert_eq!(spec.hsl()[0][1], HSL_GAIN_LIMIT);
        assert_eq!(spec.hsl()[0][2], -HSL_GAIN_LIMIT);
    }

    /// 여유는 기본이 중립이어야 한다.
    ///
    /// 이 값이 기본으로 켜지면 모든 사진의 룩이 바뀌고 화질·색 하네스의 기준선이
    /// 무효가 된다. 켜는 것은 제품 결정이므로 기본은 꺼져 있어야 한다.
    #[test]
    fn headroom_is_neutral_by_default() {
        let spec = EditSpec::neutral();
        assert_eq!(spec.highlight_headroom(), HEADROOM_NEUTRAL);
        assert!(spec.is_neutral());
    }

    /// 여유를 바꾸면 더 이상 중립이 아니어야 한다.
    ///
    /// `is_neutral()`이 이 값을 빠뜨리면 편집이 있는데 없다고 보고하게 되고, 사이드카
    /// 저장이나 캐시 무효화가 조용히 건너뛰어진다.
    #[test]
    fn changing_headroom_breaks_neutrality() {
        let mut spec = EditSpec::neutral();
        spec.set_highlight_headroom(1.41);
        assert!(!spec.is_neutral());
        assert!((spec.highlight_headroom() - 1.41).abs() < 1e-6);
    }

    /// 1.0 미만은 1.0으로 올라와야 한다.
    ///
    /// 그 아래는 화이트를 1보다 크게 만들려는 요청이며 표현할 수 없다.
    #[test]
    fn headroom_below_one_is_clamped_up() {
        let mut spec = EditSpec::neutral();
        spec.set_highlight_headroom(0.5);
        assert_eq!(spec.highlight_headroom(), HEADROOM_NEUTRAL);
        spec.set_highlight_headroom(-3.0);
        assert_eq!(spec.highlight_headroom(), HEADROOM_NEUTRAL);
    }

    /// 상한을 넘으면 상한으로 잘려야 한다.
    #[test]
    fn headroom_above_max_is_clamped_down() {
        let mut spec = EditSpec::neutral();
        spec.set_highlight_headroom(100.0);
        assert_eq!(spec.highlight_headroom(), HEADROOM_MAX);
    }

    /// NaN은 무시하고 이전 값을 유지해야 한다.
    #[test]
    fn headroom_ignores_nan() {
        let mut spec = EditSpec::neutral();
        spec.set_highlight_headroom(1.6);
        spec.set_highlight_headroom(f32::NAN);
        assert!((spec.highlight_headroom() - 1.6).abs() < 1e-6);
    }

    /// 초기 상태는 보정이 없는 중립 상태여야 한다.
    #[test]
    fn neutral_spec_has_no_adjustment() {
        let spec = EditSpec::neutral();
        assert_eq!(spec.exposure_ev(), 0.0);
        assert_eq!(spec.contrast(), CONTRAST_NEUTRAL);
        assert!(spec.is_neutral());
        assert_eq!(spec, EditSpec::default());
    }

    /// 대비도 범위로 클램프되고 NaN은 무시되어야 한다.
    #[test]
    fn contrast_is_clamped_and_nan_safe() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(1.5);
        assert_eq!(spec.contrast(), 1.5);
        assert!(!spec.is_neutral(), "대비가 1.0이 아니면 중립이 아니다");

        spec.set_contrast(100.0);
        assert_eq!(spec.contrast(), CONTRAST_MAX);
        spec.set_contrast(-1.0);
        assert_eq!(spec.contrast(), CONTRAST_MIN);

        spec.set_contrast(f32::NAN);
        assert_eq!(spec.contrast(), CONTRAST_MIN, "NaN은 무시된다");
    }

    /// 섀도·하이라이트도 범위로 클램프되고 NaN에 안전해야 한다.
    #[test]
    fn region_adjustments_are_clamped_and_nan_safe() {
        let mut spec = EditSpec::neutral();
        spec.set_shadows(0.4);
        spec.set_highlights(-0.6);
        assert_eq!(spec.shadows(), 0.4);
        assert_eq!(spec.highlights(), -0.6);
        assert!(!spec.is_neutral());

        spec.set_shadows(9.0);
        assert_eq!(spec.shadows(), REGION_ADJUST_LIMIT);
        spec.set_highlights(-9.0);
        assert_eq!(spec.highlights(), -REGION_ADJUST_LIMIT);

        spec.set_shadows(f32::NAN);
        assert_eq!(spec.shadows(), REGION_ADJUST_LIMIT, "NaN은 무시된다");
    }

    /// 섀도나 하이라이트만 바뀌어도 중립이 아니어야 한다.
    ///
    /// `is_neutral`이 일부만 보면 그 보정이 걸린 사진의 처리를 건너뛰어 **편집이
    /// 사라진 것처럼** 보인다.
    #[test]
    fn region_adjustment_alone_breaks_neutrality() {
        let mut a = EditSpec::neutral();
        a.set_shadows(0.2);
        assert!(!a.is_neutral());

        let mut b = EditSpec::neutral();
        b.set_highlights(-0.2);
        assert!(!b.is_neutral());
    }

    /// 대비만 바뀌어도 중립이 아니어야 한다.
    ///
    /// `is_neutral`이 노출만 보면 대비가 걸린 사진의 보정 단계를 건너뛰어 **편집이
    /// 사라진 것처럼** 보인다.
    #[test]
    fn contrast_alone_breaks_neutrality() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(1.3);
        assert!(!spec.is_neutral());
    }

    /// 범위 안의 값은 그대로 저장되어야 한다.
    #[test]
    fn exposure_within_range_is_stored_as_is() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.25);
        assert_eq!(spec.exposure_ev(), 1.25);
        assert!(!spec.is_neutral());
    }

    /// 범위를 벗어난 값은 경계값으로 클램프되어야 한다.
    #[test]
    fn exposure_out_of_range_is_clamped() {
        let mut spec = EditSpec::neutral();

        spec.set_exposure_ev(100.0);
        assert_eq!(spec.exposure_ev(), EXPOSURE_EV_MAX);

        spec.set_exposure_ev(-100.0);
        assert_eq!(spec.exposure_ev(), EXPOSURE_EV_MIN);
    }

    /// NaN 입력은 무시하고 직전 값을 유지해야 한다.
    #[test]
    fn nan_exposure_is_ignored() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(2.0);
        spec.set_exposure_ev(f32::NAN);
        assert_eq!(spec.exposure_ev(), 2.0);
    }

    /// 90° 회전은 사용자 방향과 자르기를 함께 돌리고, 네 번 돌리면 처음과 같다.
    /// 좌우 뒤집기는 수평 각도의 부호를 바꾸며 두 번이면 처음과 같다.
    #[test]
    fn reorient_rotates_crop_and_round_trips() {
        use crate::orientation::Orientation;
        let mut spec = EditSpec::neutral();
        assert!(spec.set_adjustments([0.0, 0.0, 0.1, 0.2, 0.6, 0.9, 5.0]));
        let start = spec;
        spec.reorient(Orientation::ROTATE_CW);
        assert_eq!(spec.user_orientation(), Orientation::ROTATE_CW);
        let [.., l, t, r, b, angle] = spec.adjustments();
        // CW: (u, v) → (1 − v, u). [0.1,0.2,0.6,0.9] → [0.1, 0.1, 0.8, 0.6].
        for (got, want) in [l, t, r, b].iter().zip([0.1, 0.1, 0.8, 0.6]) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
        assert_eq!(angle, 5.0);
        assert_eq!(
            spec.oriented(Orientation::from_libraw_flip(5)),
            Orientation::NORMAL,
            "파일 반시계 + 사용자 시계 = 원래"
        );
        for _ in 0..3 {
            spec.reorient(Orientation::ROTATE_CW);
        }
        for (got, want) in spec.adjustments().iter().zip(start.adjustments()) {
            assert!((got - want).abs() < 1e-6);
        }
        assert_eq!(spec.user_orientation(), Orientation::NORMAL);
        spec.reorient(Orientation::FLIP_HORIZONTAL);
        assert_eq!(spec.adjustments()[6], -5.0);
        spec.reorient(Orientation::FLIP_HORIZONTAL);
        assert_eq!(spec.adjustments()[6], 5.0);
        // 방향 슬롯은 k/8만 허용한다.
        let mut values = crate::basic::Basic::default().values();
        values[crate::basic::ORIENTATION_SLOT] = 0.3;
        assert!(crate::basic::Basic::from_values(&values).is_none());
        values[crate::basic::ORIENTATION_SLOT] = 0.75;
        assert!(crate::basic::Basic::from_values(&values).is_some());
    }
}
