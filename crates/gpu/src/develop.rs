//! 현상 파이프라인 — 센서값을 sRGB 픽셀로 변환한다.
//!
//! `shaders/develop.wgsl`을 실행한다. 처리 순서는 project.md §4.2의 W4 최소 경로다.
//!
//! ## 타일 단위로 동작하는 이유
//!
//! 대형 센서는 단일 텍스처에 들어가지 않는다. 실측 결과 소프트웨어 렌더러의
//! `max_texture_dimension_2d`가 8192인데, Sony α1의 센서 폭은 8704다. 최신 GPU는
//! 통상 16384를 지원하지만, GPU 메모리 예산(project.md §3의 <2GB 목표)을 지키려면
//! 실기에서도 타일링이 필요하다.
//!
//! 그래서 이 계층은 **타일 하나를 처리하는 것**을 기본 단위로 삼고, 전체 이미지는
//! 호출 측이 타일을 순회해 조립한다.

mod detail;
#[cfg(all(test, feature = "reference-tests"))]
mod detail_reference_tests;
mod mask_raster;
mod spot_patch;

use photo_core::raw_frame::{CfaColor, CfaPattern, RawFrame, RawMetadata};

use crate::context::{GpuContext, GpuError};

/// 셰이더가 지원하는 CFA/블랙 패턴의 최대 칸 수 (6x6).
const MAX_PATTERN_CELLS: usize = 36;

/// 셰이더의 워크그룹 한 변 크기. WGSL의 `@workgroup_size`와 일치해야 한다.
const WORKGROUP_SIZE: u32 = 8;

/// 현상 결과 텍스처의 포맷.
///
/// WGSL의 `texture_storage_2d<rgba8unorm, write>` 선언과 일치해야 한다. 공개하는
/// 이유는 **화면 서피스가 같은 포맷을 골라야** 타일을 그대로 복사할 수 있기 때문이다
/// ([`crate::surface::choose_surface_setup`] 참고).
///
/// 셰이더가 sRGB 전달 함수를 직접 적용하므로 이 포맷은 **비-sRGB**여야 한다.
/// `Rgba8UnormSrgb`로 바꾸면 감마가 두 번 적용된다.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// 타일 주위로 함께 업로드하는 여유분(halo) 픽셀 수.
///
/// 데모자이킹이 타일 경계 밖의 표본을 읽으므로, 여유분 없이 타일만 올리면 경계에
/// 이음선이 생긴다. 값을 줄이면 `tiling_produces_seamless_result` 테스트가 깨진다.
///
/// ## CFA 여유 4와 노이즈 반경 1
///
/// 방향성 베이어 데모자이킹이 **중첩 접근**을 한다. 적·청을 구할 때 이웃 위치의
/// 녹색을 보간해야 하고(±1), 그 녹색 보간이 다시 자기 이웃의 곡률을 본다(±2).
/// 합쳐 중심에서 **±3**까지 닿는다. 거리 가중 평균 경로의 `SAMPLE_RADIUS`(2)보다
/// 크므로 그쪽이 아니라 이쪽이 하한을 정한다.
///
/// CFA 여유 4에 노이즈 필터의 원본 반경 1을 더한다. 강도 전환에도 기존 타깃을
/// 재사용할 수 있도록 기본 경로도 선명화 최대 반경 3을 포함한 halo 8를 확보한다.
// 노이즈 반경 1 + 선명화 최대 반경 3 + 기존 CFA 여유 4.
const HALO: u32 = 8;

/// 사용자가 조정하는 현상 파라미터.
///
/// 편집 명세(`photo_core::edit::EditSpec`)에서 파생되는 값이며, 슬라이더 조작 시
/// 이 구조체만 갱신해 다시 실행한다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevelopParams {
    /// Lightroom Basic 확장(흰색·검정 계열, 외관). 모두 0이면 셰이더가 건너뛴다.
    pub basic: photo_core::basic::Basic,
    /// 화면 전용 클리핑 표시(J): 밝은 쪽 잘림은 빨강, 어두운 쪽 잘림은 파랑. 편집·저장·출력에는 없다.
    pub clip_overlay: bool,
    /// 자르기 `[왼, 위, 오른, 아래, 수평 각도]`. 자르기 후 효과(비네팅·그레인)의 좌표 기준이다.
    pub geometry: [f32; 5],
    /// 편집 확장 층(주황·보라 밴드, 파라메트릭 곡선). 모두 0이면 셰이더가 건너뛴다.
    pub extension: photo_core::extension::Extension,
    /// 마스크별 로컬 Basic 세트. 모두 0이면 셰이더가 건너뛴다.
    pub mask_locals: photo_core::mask_locals::MaskLocals,
    /// 점 제거. 업로드할 센서 영역 사본에 적용한다(셰이더는 모른다).
    pub spots: photo_core::spots::Spots,
    /// 두 번째 마스크 묶음(5~8).
    pub extra_masks: photo_core::masks::Masks,
    /// 두 번째 묶음의 로컬 값.
    pub extra_mask_locals: photo_core::mask_locals::MaskLocals,
    /// 출력 색공간(G3). 화면·썸네일은 항상 sRGB이고 내보내기만 바꾼다.
    pub output_space: photo_core::output_space::OutputSpace,
    /// 원본 좌표의 국소 보정.
    pub masks: photo_core::masks::Masks,
    /// 렌더 v2 색 편집.
    pub color_edit: photo_core::color_edit::ColorEdit,
    /// 전체 방향 적용 사진의 수동 렌즈 보정.
    pub lens: photo_core::lens::Lens,
    /// 원본 공간의 밝기/색 노이즈 감소.
    pub denoise: photo_core::denoise::Denoise,
    /// 노이즈 감소 다음의 선명화.
    pub sharpen: photo_core::sharpen::Sharpen,
    /// 유효 촬영 WB 뒤에 한 번 적용할 사용자 채널 승수.
    pub wb_adjust: [f32; 4],
    /// 선택적 카메라 프리뷰 근사 곡선. 사용자 노출·톤 앞에 적용한다.
    pub camera_look: Option<photo_core::camera_look::CameraLook>,
    /// 노출 보정 (EV).
    pub exposure_ev: f32,
    /// 톤 곡선의 로그 공간 기울기.
    ///
    /// 중간 회색(18% 반사율)을 축으로 대비를 조절한다. **1.0이면 곡선이 항등이 되어
    /// 아무 일도 일어나지 않는다** — 색측정 기준선을 잡을 때의 상태가 그것이다.
    ///
    /// 기본값을 1.0으로 두는 이유는 그것이 **색채측정적으로 옳은 상태**이기 때문이다.
    /// 18% 회색이 sRGB 중간 회색으로 정확히 가고, 그 이상의 곡선은 정확도가 아니라
    /// 제품의 "룩"에 대한 선택이다. 기본 룩은 별도로 측정해 정한다
    /// (roadmap_02 B1, docs/validation/color-accuracy.md).
    ///
    /// **주의**: 1.0이 톤 곡선을 항등으로 만들지만, 그것이 "출력이 이전과 같다"는 뜻은
    /// 아니다. 범위를 넘는 색을 색상을 유지한 채 되돌리는 처리(셰이더의 `fit_to_gamut`)는
    /// 이 값과 무관하게 항상 적용되며, 하이라이트가 있는 이미지의 출력을 바꾼다 —
    /// 이전의 채널별 잘라내기가 하이라이트에 색을 끼게 만들던 것을 고친 것이다.
    ///
    /// 0 이하는 1.0으로 보정한다 — 0이면 모든 값이 한 점으로 접히고 음수는 계조가
    /// 뒤집힌다.
    pub contrast: f32,
    /// 섀도 보정 (−1 ~ +1). 0이면 변화 없음, 양수는 어두운 부분을 들어올린다.
    ///
    /// 대비와 다른 점은 **영역에 치우친다**는 것이다. 역광 사진의 그림자를 살리면서
    /// 하늘은 그대로 두는 식의 조절이며, 양 끝(검정·흰색)은 움직이지 않는다.
    pub shadows: f32,
    /// 하이라이트 보정 (−1 ~ +1). 0이면 변화 없음, 음수는 밝은 부분을 눌러 내린다.
    pub highlights: f32,
    /// 화이트 레벨을 넘는 밝기를 담을 여유. **1.0이면 여유 없음(기본)**이다.
    ///
    /// 하이라이트가 포화될 때 채널이 동시에 잘리지 않으므로, 첫 채널이 잘린 뒤에도
    /// 남은 채널에 밝기 정보가 있다. 실측에서 포화 채널이 1~2개인 구역의 밝기 순서가
    /// 순위 상관 0.995 이상으로 온전했다(`apps/highlightcheck`) — 정보는 파이프라인을
    /// 통과하고 있었고 없는 것은 표현 범위뿐이었다.
    ///
    /// **기본이 1.0인 이유**: `f(1) = 1`을 유지하면서 1보다 큰 입력을 보여주는 단조
    /// 함수는 존재할 수 없다. 하이라이트 디테일은 **화이트가 회색이 되는 대가**로만
    /// 얻으며, 그 대가를 기본값으로 삼는 것은 제품 룩의 결정이다.
    ///
    /// 1.0 미만은 1.0으로 보정한다 — 그 아래는 화이트를 1보다 크게 만들려는 요청이며
    /// 의미가 없다.
    pub highlight_headroom: f32,
    /// 색상 밴드별 조절. `[색상 회전, 채도, 휘도]`가 여섯 밴드분이다.
    ///
    /// 밴드는 60도 간격으로 적(0°) · 황 · 녹 · 청록 · 청 · 자홍 순이다. 모두 0이면
    /// **정확히 항등**이며 셰이더가 그 단계를 통째로 건너뛴다.
    ///
    /// 색상 회전은 **회전 수**다 — 1.0이 한 바퀴다. 채도와 휘도는 배율의 증분이라
    /// 0이 1배를 뜻한다.
    pub hsl: [[f32; 3]; 6],
    /// 입력의 어느 밝기를 검정으로 볼지 (선형). **0이 중립**이다.
    pub black_point: f32,
    /// 입력의 어느 밝기를 흰색으로 볼지 (선형). **1이 중립**이다.
    pub white_point: f32,
    /// 출력 한 픽셀이 건너뛰는 센서 픽셀 수. 1이면 원본 해상도.
    ///
    /// 다중 해상도 파이프라인의 계층을 고르는 값이다. 화면 표시용 Preview는 보통
    /// 4~8 정도를 쓰고, 내보내기는 1을 쓴다. 0은 1로 취급한다.
    pub scale: u32,
}

impl Default for DevelopParams {
    /// 보정 없이 원본 해상도로 처리한다.
    fn default() -> Self {
        Self {
            basic: Default::default(),
            clip_overlay: false,
            geometry: [0.0, 0.0, 1.0, 1.0, 0.0],
            extension: Default::default(),
            mask_locals: Default::default(),
            spots: Default::default(),
            extra_masks: Default::default(),
            extra_mask_locals: Default::default(),
            output_space: Default::default(),
            masks: Default::default(),
            color_edit: Default::default(),
            lens: Default::default(),
            denoise: Default::default(),
            sharpen: Default::default(),
            camera_look: None,
            wb_adjust: [1.0; 4],
            exposure_ev: 0.0,
            contrast: 1.0,
            shadows: 0.0,
            highlights: 0.0,
            highlight_headroom: 1.0,
            hsl: [[0.0; 3]; 6],
            black_point: 0.0,
            white_point: 1.0,
            scale: 1,
        }
    }
}

impl DevelopParams {
    /// 모든 앱의 화면·썸네일·출력이 같은 편집 필드를 전달하도록 변환한다.
    pub fn from_edit(spec: &photo_core::edit::EditSpec, scale: u32) -> Self {
        Self {
            basic: spec.basic(),
            clip_overlay: false,
            geometry: {
                let [_, _, l, t, r, b, angle] = spec.adjustments();
                [l, t, r, b, angle]
            },
            extension: spec.extension(),
            mask_locals: spec.mask_locals(),
            spots: spec.spots(),
            extra_masks: spec.extra_masks(),
            extra_mask_locals: spec.extra_mask_locals(),
            output_space: Default::default(),
            masks: spec.masks(),
            color_edit: spec.color_edit(),
            lens: spec.lens(),
            denoise: spec.denoise(),
            sharpen: spec.sharpen(),
            wb_adjust: spec.wb_gains(),
            camera_look: spec.camera_look(),
            exposure_ev: spec.exposure_ev(),
            contrast: spec.contrast(),
            shadows: spec.shadows(),
            highlights: spec.highlights(),
            highlight_headroom: spec.highlight_headroom(),
            hsl: spec.hsl(),
            black_point: spec.black_point(),
            white_point: spec.white_point(),
            scale,
        }
    }

    /// 유효한 축소 배율. 0이 들어와도 1로 보정한다.
    fn effective_scale(&self) -> u32 {
        self.scale.max(1)
    }

    /// 유효한 대비 기울기. 0 이하는 항등(1.0)으로 본다.
    ///
    /// 0이면 모든 입력이 한 점으로 접히고 음수는 계조가 뒤집힌다. 둘 다 사용자가
    /// 의도할 수 없는 결과이므로 셰이더에 넘기기 전에 막는다.
    fn effective_contrast(&self) -> f32 {
        if self.contrast > 0.0 {
            self.contrast
        } else {
            1.0
        }
    }

    /// 색상 밴드 조절이 실제로 걸려 있는가.
    ///
    /// 하나라도 0이 아니면 참이다. 모두 0이면 대수적으로 항등이므로 셰이더가 그
    /// 단계를 건너뛰게 해 화소마다 여섯 밴드를 도는 비용을 없앤다.
    /// 안내 영상이 필요한가(전역 또는 마스크 로컬의 텍스처·부분 대비·안개 제거).
    pub fn needs_guide(&self) -> bool {
        self.basic.needs_guide()
            || (!self.masks.is_empty() && self.mask_locals.needs_guide())
            || (!self.extra_masks.is_empty() && self.extra_mask_locals.needs_guide())
    }

    fn hsl_is_active(&self) -> bool {
        self.hsl
            .iter()
            .flatten()
            .any(|v| v.is_finite() && *v != 0.0)
            || self.extension.has_hsl()
    }

    /// 셰이더가 읽을 형태로 옮긴다. 네 번째 성분은 정렬용 여백이다.
    fn hsl_rows(&self) -> [[f32; 4]; 6] {
        let mut out = [[0.0f32; 4]; 6];
        for (dst, src) in out.iter_mut().zip(&self.hsl) {
            for (d, s) in dst.iter_mut().zip(src) {
                // NaN이 셰이더로 들어가면 그 화소가 통째로 사라진다.
                *d = if s.is_finite() { *s } else { 0.0 };
            }
        }
        out
    }

    /// 실제로 쓸 블랙 포인트. 비정상 값은 0으로 되돌린다.
    fn effective_black_point(&self) -> f32 {
        if self.black_point.is_finite() {
            self.black_point.max(0.0)
        } else {
            0.0
        }
    }

    /// 실제로 쓸 화이트 포인트.
    ///
    /// 블랙보다 낮으면 범위가 뒤집혀 계조가 반전된다. 그런 요청은 무시하고 중립으로
    /// 되돌린다 — 셰이더에도 방어가 있지만 값의 의미를 여기서 정한다.
    fn effective_white_point(&self) -> f32 {
        let black = self.effective_black_point();
        if self.white_point.is_finite() && self.white_point > black {
            self.white_point
        } else {
            1.0f32.max(black + 1e-3)
        }
    }

    /// 실제로 쓸 하이라이트 여유. 1.0 미만과 NaN을 1.0으로 보정한다.
    fn effective_headroom(&self) -> f32 {
        if self.highlight_headroom.is_finite() && self.highlight_headroom > 1.0 {
            self.highlight_headroom
        } else {
            1.0
        }
    }
}

/// 처리할 타일.
///
/// `x`/`y`는 **센서 좌표**로 이 타일의 첫 출력 픽셀이 대응하는 위치이고,
/// `width`/`height`는 **출력 픽셀 수**다. 축소 배율이 1이 아니면 둘의 단위가
/// 달라지므로 구분해서 읽어야 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    /// 첫 출력 픽셀에 대응하는 센서 x 좌표.
    pub x: u32,
    /// 첫 출력 픽셀에 대응하는 센서 y 좌표.
    pub y: u32,
    /// 출력 폭 (픽셀 수).
    pub width: u32,
    /// 출력 높이 (픽셀 수).
    pub height: u32,
}

impl Tile {
    /// 타일의 픽셀 수.
    pub fn pixel_count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// 셰이더 유니폼과 레이아웃이 일치해야 하는 구조체.
///
/// WGSL의 정렬 규칙(vec2는 8바이트, vec4는 16바이트 경계)을 맞추기 위해 필드 순서를
/// 셰이더와 동일하게 유지한다. 순서를 바꾸면 조용히 잘못된 값이 들어간다.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct ShaderParams {
    active_area: [u32; 4],
    denoise: [f32; 4],
    sharpen: [f32; 4],
    lens_geometry: [f32; 4],
    lens_vignette: [f32; 4],
    sensor_size: [u32; 2],
    tile_origin: [u32; 2],
    tile_size: [u32; 2],
    cfa_size: [u32; 2],

    black_size: [u32; 2],
    black_scalar: f32,
    white_level: f32,

    wb: [f32; 4],
    matrix_r: [f32; 4],
    matrix_g: [f32; 4],
    matrix_b: [f32; 4],

    exposure_ev: f32,
    needs_demosaic: u32,
    // vec4 정렬을 맞추기 위한 패딩. 셰이더의 `black_per_channel`이 16바이트
    // 경계에서 시작해야 한다.
    _pad: [u32; 2],
    black_per_channel: [f32; 4],

    source_origin: [u32; 2],
    source_size: [u32; 2],

    scale: u32,
    contrast: f32,
    /// 입력 화소당 값의 개수. 셰이더가 CFA 경로와 다채널 경로를 가르는 데 쓴다.
    channels: u32,
    shadows: f32,
    highlights: f32,
    /// 화이트 레벨을 넘는 밝기를 담을 여유. 1.0이면 여유 없음(항등).
    highlight_headroom: f32,
    /// 색상 밴드 조절이 걸려 있는가. 0이면 셰이더가 그 단계를 건너뛴다.
    hsl_active: u32,
    /// 입력의 어느 밝기를 검정으로 볼지 (선형). 0이 중립이다.
    black_point: f32,
    /// 입력의 어느 밝기를 흰색으로 볼지 (선형). 1이 중립이다.
    white_point: f32,
    /// 기존 패딩 첫 슬롯을 사용하는 카메라 색감 곡선 활성화 플래그.
    look_active: u32,
    /// 200바이트의 스칼라/벡터 부분을 hsl의 208바이트 시작 위치에 맞춘다.
    _pad3: [u32; 2],
    /// 색상 밴드별 (색상 회전, 채도, 휘도, 여백).
    ///
    /// 유니폼 배열의 원소는 16바이트 경계에 놓여야 하므로 `[f32; 3]`이 아니라 4다.
    hsl: [[f32; 4]; 6],
    // WGSL과 같은 16바이트 배열 원소 정렬이다.
    camera_look: [[f32; 4]; photo_core::camera_look::LOOK_POINTS],
    // WGSL 유니폼 구조체는 전체 크기가 16바이트의 배수여야 한다. Rust의
    // `#[repr(C)]`는 최대 정렬이 4라 그렇게 맞춰 주지 않으므로 직접 채운다.
    //
    // 스칼라/벡터 및 패딩 208 + HSL 96 + 카메라 곡선 528 = 832바이트다.
    mask_active: [u32; 4],
    mask_data: [[f32; 4]; 144],
    color_active: [u32; 4],
    color_data: [[f32; 4]; 20],
    /// Lightroom Basic 확장. 셰이더 `Params.basic`과 같은 두 vec4다.
    basic: [[f32; 4]; 2],
    /// 안내 영상 대기광(카메라 RGB)과 준비 표시(w: 1 준비, 0 없음).
    guide: [f32; 4],
    /// 화면 전용 표시. x: 클리핑 표시(J).
    display: [u32; 4],
    /// 자르기 후 효과. [0] 비네팅(양·중간점·원형도·페더), [1] 그레인(양·크기·거칠기·켜짐),
    /// [2]·[3] 활성 영역 정규 좌표 → 자르기 정규 좌표 아핀 행(x·y 계수와 이동, w는 출력 폭·높이 px).
    effects: [[f32; 4]; 4],
    /// 확장 층. [0] 주황 색조·채도·광도·켜짐, [1] 보라 색조·채도·광도·곡선 켜짐,
    /// [2] 곡선 제어점 x1~x4, [3] y1~y4, [4] 접선 t0~t3, [5] t4·t5(x0=y0=0, x5=y5=1).
    extension: [[f32; 4]; 6],
    /// 마스크별 로컬 값. x: 켜짐(마스크가 있고 로컬 값이 하나라도 있을 때).
    mask_local: [u32; 4],
    mask_locals: [[f32; 4]; 16],
    /// 두 번째 마스크 묶음(5~8).
    mask_data2: [[f32; 4]; 144],
    mask_locals2: [[f32; 4]; 16],
    /// 출력 색공간. 행 = 선형 sRGB → 목표 원색, [0].w 켜짐, [1].w 감마 곡선, [2].w 감마.
    output: [[f32; 4]; 3],
    _pad2: [u32; 0],
}

/// 구조체를 바이트 슬라이스로 본다.
///
/// `#[repr(C)]` POD를 GPU 버퍼에 올리기 위한 변환이다. `bytemuck`을 쓰지 않는 이유는
/// 의존성 하나를 아끼려는 것이며, 대상 타입이 이 파일 안에서만 쓰이는 단일 POD여서
/// 안전성을 눈으로 확인할 수 있다.
fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: T는 #[repr(C)]인 POD이며 패딩 바이트를 포함해 읽기만 한다.
    // 반환 슬라이스의 수명은 입력 참조에 묶인다.
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

/// CFA 색을 셰이더가 쓰는 인덱스로 변환한다.
fn color_index(color: CfaColor) -> u32 {
    match color {
        CfaColor::Red => 0,
        CfaColor::Green => 1,
        CfaColor::Blue => 2,
        CfaColor::Emerald => 3,
    }
}

/// CFA 패턴을 셰이더용 (크기, 색 인덱스 배열)로 평탄화한다.
///
/// 베이어와 X-Trans를 같은 표현으로 통일하는 것이 목적이다. 셰이더가 패턴 크기만
/// 알면 두 경우를 같은 코드로 처리할 수 있어, 분기가 줄고 X-Trans 전용 경로를
/// 따로 만들지 않아도 된다.
fn flatten_cfa(cfa: &CfaPattern) -> ([u32; 2], Vec<u32>) {
    match cfa {
        CfaPattern::Bayer(p) => ([2, 2], p.iter().map(|c| color_index(*c)).collect()),
        CfaPattern::XTrans(p) => ([6, 6], p.iter().map(|c| color_index(*c)).collect()),
        // 데모자이킹을 하지 않는 경우에도 셰이더가 색 조회를 하므로 유효한 패턴이
        // 필요하다. 모든 칸을 녹색으로 두어 단일 채널처럼 취급한다.
        CfaPattern::Monochrome | CfaPattern::NoCfa => ([1, 1], vec![1]),
    }
}

/// GPU에 올려 둔 센서 데이터.
///
/// 파라미터만 바뀌는 반복 렌더링에서 재사용한다. 슬라이더를 끄는 동안 센서는 바뀌지
/// 않으므로, 이것을 다시 만들지 않는 것이 응답성의 핵심이다.
pub struct SensorUpload {
    texture: wgpu::Texture,
    /// 업로드된 영역의 좌상단 (센서 좌표).
    origin: (u32, u32),
    /// 업로드된 영역의 크기.
    size: (u32, u32),
    /// 입력 화소당 값의 개수. 1이면 CFA, 3~4면 이미 색이 분리된 데이터다.
    channels: u32,
}

impl std::fmt::Debug for SensorUpload {
    /// 진단에 필요한 범위만 노출한다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensorUpload")
            .field("origin", &self.origin)
            .field("size", &self.size)
            .finish()
    }
}

impl SensorUpload {
    /// 업로드된 영역의 좌상단 (센서 좌표).
    pub fn origin(&self) -> (u32, u32) {
        self.origin
    }

    /// 업로드된 영역의 크기.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// 입력 화소당 값의 개수.
    pub fn channels(&self) -> u32 {
        self.channels
    }

    /// 업로드에 쓰인 GPU 메모리 (바이트). 예산 관리와 진단용이다.
    ///
    /// 3채널 입력은 4채널 텍스처로 넓혀 올리므로 실제 사용량은 입력보다 크다.
    pub fn byte_size(&self) -> u64 {
        let texture_channels: u32 = if self.channels == 1 { 1 } else { 4 };
        u64::from(self.size.0) * u64::from(self.size.1) * u64::from(texture_channels) * 2
    }
}

/// 타일 하나에 대응하는 상주 GPU 자원.
struct TileTarget {
    /// 렌더 대상. `x`/`y`는 센서 좌표, `width`/`height`는 출력 픽셀 수다.
    tile: Tile,
    output: wgpu::Texture,
    /// 프레임마다 내용만 덮어쓰는 유니폼 버퍼.
    params: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// 이 타일이 참조하는 센서 업로드 영역의 좌상단.
    source_origin: (u32, u32),
    /// 이 타일이 참조하는 센서 업로드 영역의 크기.
    source_size: (u32, u32),
    /// 입력 화소당 값의 개수.
    channels: u32,
    /// 단계 분리 패스도 동일한 센서 텍스처를 참조한다.
    sensor: wgpu::Texture,
}

/// 한 프레임을 반복 렌더링하기 위한 상주 GPU 자원.
///
/// ## 왜 자원을 들고 있어야 하는가
///
/// 슬라이더를 끄는 동안 바뀌는 것은 [`DevelopParams`] 하나뿐이다. 그런데 타일마다
/// 출력 텍스처와 버퍼를 새로 만들면 프레임당 할당이 타일 수에 비례해 늘어나고, 더
/// 나쁜 것은 **동기화**다. 타일마다 제출하고 결과를 매핑해 기다리면 프레임당
/// CPU↔GPU 왕복이 타일 수만큼 생긴다. 6타일이면 왕복 6회다.
///
/// 이것이 이론이 아니라 실측이라는 근거는 다음이다. GTX 1070에서 Nikon Z 8(45.7MP)의
/// 출력 픽셀을 12배 줄여도(1.27MP → 0.10MP) 프레임 시간은 1.7배만 줄었다
/// (9.30ms / 14.84ms / 15.51ms). 즉 지연의 대부분이 **출력 해상도와 무관한 고정
/// 비용**이었고, 그 크기는 타일 수와 센서 크기에 비례했다.
///
/// 그래서 이 타입은 자원을 한 번 만들어 들고 있고, [`DevelopPipeline::render_frame`]이
/// 모든 타일을 하나의 커맨드 인코더에 담아 단일 제출로 실행한 뒤 한 번만 기다린다.
/// 실제 에디터가 한 프레임을 처리하는 형태가 그것이다.
pub struct DevelopTargets {
    tiles: Vec<TileTarget>,
    /// CFA 패턴 크기. 유니폼을 다시 채울 때 필요하다.
    cfa_size: [u32; 2],
    /// 블랙 레벨 패턴 크기. `[0, 0]`이면 스칼라 경로다.
    black_size: [u32; 2],
    // 패턴 버퍼는 바인드 그룹이 참조하는 동안 살아 있어야 한다. 읽지는 않으므로
    // 이름에 밑줄을 붙여 의도를 드러낸다.
    _cfa: wgpu::Buffer,
    _black: wgpu::Buffer,
    /// 사진 타깃 수명에 묶인 제한 디테일 캐시.
    detail_cache: std::sync::Mutex<detail::Cache>,
    /// 래스터 마스크 격자. 편집마다 바뀔 수 있어 타일 그룹과 따로 교체한다.
    mask_rasters: std::sync::Mutex<mask_raster::Bindings>,
    metadata: RawMetadata,
    display_only: bool,
}

impl DevelopTargets {
    /// 화면 출력은 남겨 둔 채 교체 전에 재계산 가능한 중간 캐시만 비운다.
    pub fn clear_detail_cache(&self) {
        *self.detail_cache.lock().unwrap_or_else(|e| e.into_inner()) = detail::Cache::default();
    }

    /// 현재 준비된 래스터 마스크 격자 텍스처 바이트(대체 1×1 포함).
    pub fn mask_raster_byte_size(&self) -> u64 {
        self.mask_rasters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .byte_size()
    }

    /// 국소 조절 안내 영상이 올라가 있는가.
    pub fn guide_ready(&self) -> bool {
        self.mask_rasters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .guide
            .key
            != 0
    }

    /// 명세의 래스터 참조가 모두 실제 격자로 준비되어 있는지 반환한다. 누락 격자로
    /// 준비된 슬롯이 있으면 `false`라서 호출 측이 격자를 얻은 뒤 다시 준비할 수 있다.
    pub fn mask_rasters_ready(&self, masks: photo_core::masks::Masks) -> bool {
        self.mask_rasters_ready_tagged(masks, 0)
    }

    /// [`Self::mask_rasters_ready`]에 화면 전용 초안 세대(`tag`, 0은 참조 격자)까지 대조한다.
    pub fn mask_rasters_ready_tagged(&self, masks: photo_core::masks::Masks, tag: u64) -> bool {
        let bindings = self.mask_rasters.lock().unwrap_or_else(|e| e.into_inner());
        bindings.tag == tag
            && bindings.check(masks).is_ok()
            && bindings
                .ids
                .iter()
                .zip(bindings.present)
                .all(|(id, present)| id.is_none() || present)
    }

    /// 렌더 명세와 격자 참조를 대조하고 바인드 그룹을 돌려준다.
    fn mask_group(&self, masks: photo_core::masks::Masks) -> Result<wgpu::BindGroup, GpuError> {
        let bindings = self.mask_rasters.lock().unwrap_or_else(|e| e.into_inner());
        bindings.check(masks)?;
        Ok(bindings.group.clone())
    }

    /// 센서/출력과 별도로 보관 중인 디테일 캐시 바이트를 반환한다.
    pub fn detail_cache_byte_size(&self) -> u64 {
        self.detail_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bytes()
    }

    /// 현재 타일의 센서와 RGBA 텍스처 논리 바이트 합계다. 드라이버 전체 메모리와 구분한다.
    pub fn resident_byte_size(&self) -> u64 {
        if self.display_only {
            // 모든 표시 타일이 하나의 1×1 R16Uint placeholder를 공유한다.
            return self.output_byte_size() + 2;
        }
        self.tiles
            .iter()
            .map(|t| {
                u64::from(t.source_size.0)
                    * u64::from(t.source_size.1)
                    * if t.channels == 1 { 2 } else { 8 }
                    + t.tile.pixel_count()
                        * if t.output.format() == OUTPUT_FORMAT {
                            4
                        } else {
                            16
                        }
            })
            .sum::<u64>()
            + self
                .detail_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .bytes()
            + self.mask_raster_byte_size()
    }
    /// 담고 있는 타일 수.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// 출력 텍스처가 차지하는 GPU 메모리 (바이트). 예산 관리와 진단용이다.
    pub fn output_byte_size(&self) -> u64 {
        self.tiles
            .iter()
            .map(|t| {
                t.tile.pixel_count()
                    * if t.output.format() == OUTPUT_FORMAT {
                        4
                    } else {
                        16
                    }
            })
            .sum()
    }

    /// 타일별 출력 텍스처와 크기.
    ///
    /// 화면에 그리는 경로가 이 텍스처를 표본으로 읽는다. 크레이트 밖으로 텍스처를
    /// 노출하지 않는 이유는, 수명과 사용 플래그를 이 타입이 책임지기 때문이다.
    pub(crate) fn outputs(&self) -> impl Iterator<Item = (&wgpu::Texture, u32, u32)> {
        self.tiles
            .iter()
            .map(|t| (&t.output, t.tile.width, t.tile.height))
    }
}

/// 블랙 레벨 패턴을 셰이더가 읽을 형태로 펼친다.
///
/// 패턴이 없거나 담을 수 없으면 크기 `[0, 0]`을 반환한다. 그것이 셰이더에게
/// 스칼라 경로를 쓰라고 알리는 신호다.
///
/// **값이 모두 같은 패턴도 스칼라로 접는다.** 실측에서 흔한 경우이며(Leica SL2의
/// 2x2는 네 칸 모두 511, Fujifilm X-T50의 6x6은 서른여섯 칸 모두 1020), 접지 않으면
/// 데모자이킹이 표본마다 나머지 연산 두 번과 스토리지 읽기 한 번을 치른다. 실측에서
/// 렌더링이 1.5~1.7배 느려졌다([phase0-benchmark
/// §5.4](../../../docs/validation/phase0-benchmark.md)).
///
/// 접을 때 쓸 스칼라 값은 [`effective_black_scalar`]가 정한다 — `global`을 쓰면
/// 안 되는 이유가 거기 있다.
fn black_pattern_cells(meta: &RawMetadata) -> ([u32; 2], Vec<f32>) {
    match &meta.black_level.pattern {
        // 균일한 패턴은 위치 정보를 담고 있지 않으므로 스칼라와 같다.
        Some(p) if p.uniform_value().is_some() => ([0, 0], vec![0.0f32]),
        // CFA 색마다 값이 하나인 패턴은 채널별 보정으로 접는다(`cfa_black_fold`).
        Some(_) if cfa_black_fold(meta).is_some() => ([0, 0], vec![0.0f32]),
        Some(p) if p.values().len() <= MAX_PATTERN_CELLS => (
            [p.cols(), p.rows()],
            p.values().iter().map(|v| *v as f32).collect(),
        ),
        _ => ([0, 0], vec![0.0f32]),
    }
}

/// 셰이더의 스칼라 경로에 넘길 블랙 레벨.
///
/// 패턴이 균일하면 **패턴 값**이고, 패턴이 없으면 `global`이다. 패턴이 위치에 따라
/// 실제로 다르면 셰이더가 스칼라를 쓰지 않으므로 값은 의미가 없다 — 그때도 `global`을
/// 넘긴다.
///
/// `global`을 무조건 쓰면 안 된다. 패턴을 담은 파일은 `global`이 0인 경우가 많아
/// (Leica SL2, DJI FC6310) **차감이 사라지고 검은 부분이 들린다.** 오류가 나지 않는
/// 종류의 결함이므로 값의 출처를 여기 한곳으로 모았다.
fn effective_black_scalar(meta: &RawMetadata) -> f32 {
    if let Some((scalar, _)) = cfa_black_fold(meta) {
        return scalar as f32;
    }
    meta.black_level
        .uniform_base()
        .unwrap_or(meta.black_level.global) as f32
}

/// 셰이더에 넘길 채널별 블랙 보정. 패턴을 접었으면 색별 차이를 더한 값이다.
fn effective_black_per_channel(meta: &RawMetadata) -> [f32; 4] {
    let per_channel =
        cfa_black_fold(meta).map_or(meta.black_level.per_channel, |(_, folded)| folded);
    per_channel.map(|value| value as f32)
}

/// 위치별 블랙 패턴이 CFA 색만으로 결정되면 `(스칼라, 채널별 보정)`으로 접는다.
///
/// DJI FC6310의 2x2 `[3198, 3193, 3193, 3198]`은 RGGB에서 R·B 3198, G 3193이다.
/// 데모자이킹 경로는 모든 표본을 그 자리의 실제 CFA 색으로 읽으므로(`black_at`의
/// `color`), 색별 값이 같으면 위치 조회 없이 같은 차감이 된다. 실측에서 20MP 1/4
/// NR 전체 재계산이 72.6→39.9ms였다(로드맵120 D2).
///
/// 셰이더는 `f32(기준) + f32(보정)`을 더한다. 모든 값이 2^24 미만인 정수이면 두
/// 경로 모두 정확히 같은 f32가 되어 결과가 바이트 단위로 같다. 이미 색이 분리된
/// 입력은 한 위치에서 세 색을 모두 읽어 이 전제가 깨지므로 접지 않는다.
pub(crate) fn cfa_black_fold(meta: &RawMetadata) -> Option<(u32, [u32; 4])> {
    const EXACT: u64 = 1 << 24;
    #[cfg(test)]
    if tests::NO_BLACK_FOLD.with(std::cell::Cell::get) {
        return None;
    }
    let pattern = meta.black_level.pattern.as_ref()?;
    if !meta.cfa.needs_demosaic() || pattern.uniform_value().is_some() {
        return None;
    }
    let (rows, cols) = (pattern.rows() as usize, pattern.cols() as usize);
    let (cfa_size, cfa_cells) = flatten_cfa(&meta.cfa);
    let (cfa_cols, cfa_rows) = (cfa_size[0] as usize, cfa_size[1] as usize);
    if rows == 0 || cols == 0 || pattern.values().len() != rows * cols {
        return None;
    }
    let mut by_color = [None::<u32>; 4];
    // 두 주기의 최소공배수 격자를 훑으면 모든 (패턴 칸, CFA 칸) 조합을 한 번씩 본다.
    for row in 0..lcm(rows, cfa_rows) {
        for col in 0..lcm(cols, cfa_cols) {
            let color = cfa_cells[(row % cfa_rows) * cfa_cols + col % cfa_cols] as usize;
            let value = pattern.values()[(row % rows) * cols + col % cols];
            match by_color[color] {
                Some(seen) if seen != value => return None,
                _ => by_color[color] = Some(value),
            }
        }
    }
    let base = by_color.iter().flatten().copied().min()?;
    let mut per_channel = meta.black_level.per_channel;
    for (offset, value) in per_channel.iter_mut().zip(by_color) {
        *offset = offset.checked_add(value.unwrap_or(base) - base)?;
        if u64::from(*offset) >= EXACT {
            return None;
        }
    }
    (u64::from(base) < EXACT).then_some((base, per_channel))
}

/// 두 양수의 최소공배수.
fn lcm(a: usize, b: usize) -> usize {
    /// 유클리드 호제법으로 최대공약수를 구한다.
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    a / gcd(a, b) * b
}

/// 방향 적용 중심을 센서 정규화 좌표로 옮기며 픽셀 거리와 방사 계수는 유지한다.
fn sensor_lens(meta: &RawMetadata, lens: photo_core::lens::Lens) -> photo_core::lens::Lens {
    let mut values = lens.values();
    if meta.orientation.swap_xy {
        values.swap(1, 2);
    }
    if meta.orientation.flip_x {
        values[1] = 1.0 - values[1];
    }
    if meta.orientation.flip_y {
        values[2] = 1.0 - values[2];
    }
    photo_core::lens::Lens::new(values).expect("검증된 중심의 방향 변환")
}

/// 단조 축과 교차축 중심 극값을 함께 평가해 bilinear 표본을 포함한 센서 사각형을 구한다.
fn lens_region(meta: &RawMetadata, params: DevelopParams, tile: Tile) -> Result<Tile, GpuError> {
    let area = meta.active_area;
    let scale = params.effective_scale();
    let width = (area.width / scale).max(1);
    let height = (area.height / scale).max(1);
    let error =
        || GpuError::DeviceUnavailable("렌즈 출력 타일이 활성 사진 범위를 벗어났습니다.".into());
    let x = tile.x.checked_sub(area.left).ok_or_else(error)?;
    let y = tile.y.checked_sub(area.top).ok_or_else(error)?;
    if tile.width == 0
        || tile.height == 0
        || x % scale != 0
        || y % scale != 0
        || u64::from(x / scale) + u64::from(tile.width) > u64::from(width)
        || u64::from(y / scale) + u64::from(tile.height) > u64::from(height)
    {
        return Err(error());
    }
    let lens = sensor_lens(meta, params.lens);
    let transform =
        photo_core::lens::LensTransform::new(area.width, area.height, lens).ok_or_else(error)?;
    let a = [(x / scale) as f32 + 0.5, (y / scale) as f32 + 0.5];
    let b = [
        a[0] + (tile.width - 1) as f32,
        a[1] + (tile.height - 1) as f32,
    ];
    let a = [a[0] / width as f32, a[1] / height as f32];
    let b = [b[0] / width as f32, b[1] / height as f32];
    let center = lens.values();
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for qx in [a[0], b[0], center[1].clamp(a[0], b[0])] {
        for qy in [a[1], b[1], center[2].clamp(a[1], b[1])] {
            let p = transform.source_coordinates([qx, qy]).ok_or_else(error)?;
            for i in 0..2 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
    let left = ((lo[0] * area.width as f32 - 2.0).floor().max(0.0) as u32).min(area.width - 1);
    let top = ((lo[1] * area.height as f32 - 2.0).floor().max(0.0) as u32).min(area.height - 1);
    let right =
        ((hi[0] * area.width as f32 + 2.0).ceil().max(1.0) as u32).clamp(left + 1, area.width);
    let bottom =
        ((hi[1] * area.height as f32 + 2.0).ceil().max(1.0) as u32).clamp(top + 1, area.height);
    Ok(Tile {
        x: area.left + left,
        y: area.top + top,
        width: right - left,
        height: bottom - top,
    })
}

/// 센서 타깃의 좌표/패턴/색 보정을 비교하되 동일 NaN 비트는 기존 WB 폴백으로 처리한다.
fn same_source_metadata(a: &RawMetadata, b: &RawMetadata) -> bool {
    a.sensor_width == b.sensor_width
        && a.sensor_height == b.sensor_height
        && a.active_area == b.active_area
        && a.orientation == b.orientation
        && a.cfa == b.cfa
        && a.colors == b.colors
        && a.black_level == b.black_level
        && a.white_level == b.white_level
        && a.color.white_balance_applied == b.color.white_balance_applied
        && a.color.camera_multipliers.map(f32::to_bits)
            == b.color.camera_multipliers.map(f32::to_bits)
        && a.color.reference_multipliers.map(f32::to_bits)
            == b.color.reference_multipliers.map(f32::to_bits)
        && a.color.rgb_from_camera.map(f32::to_bits) == b.color.rgb_from_camera.map(f32::to_bits)
}

/// 타일 하나에 넘길 셰이더 유니폼을 채운다.
fn build_shader_params(
    meta: &RawMetadata,
    targets: &DevelopTargets,
    target: &TileTarget,
    params: DevelopParams,
) -> ShaderParams {
    // 화이트밸런스는 녹색 기준으로 정규화한다. 카메라가 기록한 원값은 1024 단위
    // 정수처럼 나오기도 해서 그대로 곱하면 이미지가 날아간다.
    //
    // 촬영 시 계수가 없으면 카메라 기준(주광) 계수로 넘어간다. **중성으로 되돌리면
    // 안 된다** — 채널별 감도가 크게 다른 센서에서는 중성 승수가 곧 잘못된 색이다.
    // Sigma SD1 Merrill의 X3F가 그 경우이며 적색이 음수로 떨어져 죽어 있었다.
    let mut wb = normalized_wb(&meta.color.effective_multipliers());
    for (gain, adjustment) in wb.iter_mut().zip(params.wb_adjust) {
        if adjustment.is_finite() && adjustment > 0.0 {
            *gain *= adjustment.clamp(0.25, 4.0);
        }
    }
    let m = &meta.color.rgb_from_camera;

    ShaderParams {
        active_area: [
            meta.active_area.left,
            meta.active_area.top,
            meta.active_area.width,
            meta.active_area.height,
        ],
        sharpen: {
            let [a, r, t] = params.sharpen.values();
            [a, r, t, 0.0]
        },
        denoise: {
            let [l, c, d] = params.denoise.values();
            [l, c, d, 0.0]
        },
        lens_geometry: {
            let [k, cx, cy, ..] = sensor_lens(meta, params.lens).values();
            [k, cx, cy, if params.lens.is_identity() { 0.0 } else { 1.0 }]
        },
        lens_vignette: {
            let [_, _, _, ev, radius, midpoint] = params.lens.values();
            [ev, radius, midpoint, 0.0]
        },
        sensor_size: [meta.sensor_width, meta.sensor_height],
        tile_origin: [target.tile.x, target.tile.y],
        tile_size: [target.tile.width, target.tile.height],
        cfa_size: targets.cfa_size,
        black_size: targets.black_size,
        black_scalar: effective_black_scalar(meta),
        white_level: meta.white_level as f32,
        wb,
        matrix_r: [m[0], m[1], m[2], m[3]],
        matrix_g: [m[4], m[5], m[6], m[7]],
        matrix_b: [m[8], m[9], m[10], m[11]],
        exposure_ev: params.exposure_ev,
        needs_demosaic: u32::from(meta.cfa.needs_demosaic()),
        _pad: [0, 0],
        black_per_channel: effective_black_per_channel(meta),
        source_origin: [target.source_origin.0, target.source_origin.1],
        source_size: [target.source_size.0, target.source_size.1],
        scale: params.effective_scale(),
        contrast: params.effective_contrast(),
        channels: target.channels,
        shadows: params.shadows.clamp(-1.0, 1.0),
        highlights: params.highlights.clamp(-1.0, 1.0),
        highlight_headroom: params.effective_headroom(),
        hsl_active: u32::from(params.hsl_is_active()),
        black_point: params.effective_black_point(),
        white_point: params.effective_white_point(),
        look_active: u32::from(params.camera_look.is_some()),
        _pad3: [0; 2],
        hsl: params.hsl_rows(),
        camera_look: std::array::from_fn(|i| match params.camera_look {
            Some(look) => {
                let p = look.samples()[i];
                [
                    f32::from(p[0]) / 65535.0,
                    f32::from(p[1]) / 65535.0,
                    f32::from(p[2]) / 65535.0,
                    0.0,
                ]
            }
            None => [0.0; 4],
        }),
        mask_active: [
            u32::from(!params.masks.is_empty() || !params.extra_masks.is_empty()),
            u32::from(!params.extra_masks.is_empty()),
            0,
            0,
        ],
        mask_data: params.masks.uniform(),
        color_active: [u32::from(!params.color_edit.is_identity()), 0, 0, 0],
        color_data: params.color_edit.uniform(),
        basic: {
            let v = params.basic.values();
            [[v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]]]
        },
        guide: {
            let slot = targets
                .mask_rasters
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let [r, g, b] = slot.guide.atmosphere;
            [r, g, b, if slot.guide.key != 0 { 1.0 } else { 0.0 }]
        },
        display: [u32::from(params.clip_overlay), 0, 0, 0],
        effects: effects_uniform(meta, &params),
        extension: extension_uniform(&params.extension),
        mask_local: [
            u32::from(
                (!params.masks.is_empty() && !params.mask_locals.is_identity())
                    || (!params.extra_masks.is_empty() && !params.extra_mask_locals.is_identity()),
            ),
            0,
            0,
            0,
        ],
        mask_locals: params.mask_locals.uniform(),
        mask_data2: params.extra_masks.uniform(),
        mask_locals2: params.extra_mask_locals.uniform(),
        output: output_uniform(params.output_space),
        _pad2: [],
    }
}

/// 출력 색공간 유니폼. sRGB면 모두 꺼진다.
fn output_uniform(space: photo_core::output_space::OutputSpace) -> [[f32; 4]; 3] {
    use photo_core::output_space::{OutputSpace, Transfer};
    let m = space.from_srgb();
    let (gamma_on, gamma) = match space.transfer() {
        Transfer::Srgb => (0.0, 1.0),
        Transfer::Gamma(g) => (1.0, g as f32),
    };
    let on = if space == OutputSpace::Srgb { 0.0 } else { 1.0 };
    let row = |r: usize, w: f32| [m[r][0] as f32, m[r][1] as f32, m[r][2] as f32, w];
    [row(0, on), row(1, gamma_on), row(2, gamma)]
}

/// 확장 층 유니폼. 곡선 제어점과 접선은 CPU 기준 구현(`parametric_points`)이 계산한다.
fn extension_uniform(ext: &photo_core::extension::Extension) -> [[f32; 4]; 6] {
    use photo_core::extension::Slot;
    let (x, y, t) = photo_core::extension::parametric_points(ext);
    [
        [
            ext.get(Slot::OrangeHue),
            ext.get(Slot::OrangeSaturation),
            ext.get(Slot::OrangeLuminance),
            if ext.has_hsl() { 1.0 } else { 0.0 },
        ],
        [
            ext.get(Slot::PurpleHue),
            ext.get(Slot::PurpleSaturation),
            ext.get(Slot::PurpleLuminance),
            if ext.has_curve() { 1.0 } else { 0.0 },
        ],
        [x[1], x[2], x[3], x[4]],
        [y[1], y[2], y[3], y[4]],
        [t[0], t[1], t[2], t[3]],
        [t[4], t[5], 0.0, 0.0],
    ]
}

/// 자르기 후 효과 유니폼. 효과가 없으면 모두 0이라 셰이더가 건너뛴다.
///
/// 효과는 최종 자르기 사진 기준이다. 센서 활성 영역의 정규 좌표를 파일 방향 → 사용자 방향 →
/// 수평·자르기로 보내는 변환은 모두 아핀이므로, 세 점의 상으로 한 번에 구해 넘긴다.
fn effects_uniform(meta: &RawMetadata, params: &DevelopParams) -> [[f32; 4]; 4] {
    use photo_core::basic::Effect;
    let basic = params.basic;
    if !basic.has_effects() {
        return [[0.0; 4]; 4];
    }
    let mut spec = photo_core::edit::EditSpec::neutral();
    let [l, t, r, b, angle] = params.geometry;
    let _ = spec.set_adjustments([0.0, 0.0, l, t, r, b, angle]);
    let orientation =
        meta.orientation
            .then(photo_core::orientation::Orientation::from_libraw_flip(
                basic.orientation_code(),
            ));
    let (ow, oh) = orientation.output_size(meta.active_area.width, meta.active_area.height);
    let geometry = photo_core::geometry::Geometry::new(ow, oh, &spec);
    let map = |p: [f32; 2]| geometry.forward(orientation.forward(p));
    let origin = map([0.0, 0.0]);
    let x = map([1.0, 0.0]);
    let y = map([0.0, 1.0]);
    let (width, height) = geometry.output_size();
    [
        [
            basic.effect(Effect::VignetteAmount),
            basic.effect(Effect::VignetteMidpoint),
            basic.effect(Effect::VignetteRoundness),
            basic.effect(Effect::VignetteFeather),
        ],
        [
            basic.effect(Effect::GrainAmount),
            basic.effect(Effect::GrainSize),
            basic.effect(Effect::GrainRoughness),
            1.0,
        ],
        [x[0] - origin[0], y[0] - origin[0], origin[0], width as f32],
        [x[1] - origin[1], y[1] - origin[1], origin[1], height as f32],
    ]
}

/// 현상 파이프라인.
///
/// 셰이더 모듈과 바인드 그룹 레이아웃을 한 번만 만들어 재사용한다. 슬라이더 조작마다
/// 파이프라인을 다시 만들면 16ms 예산을 지킬 수 없다.
pub struct DevelopPipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    /// 래스터 마스크 격자(그룹 2) 레이아웃. 직접 경로와 톤 단계가 공유한다.
    mask_layout: wgpu::BindGroupLayout,
    /// 직접 경로는 그룹 1을 쓰지 않으므로 빈 그룹으로 자리를 채운다.
    empty_group: wgpu::BindGroup,
    output_format: wgpu::TextureFormat,
    detail: std::sync::OnceLock<detail::Pipeline>,
}

impl DevelopPipeline {
    /// 호출자의 교체/출력 메모리 예산에 포함할 제한 중간 캐시 상한.
    pub fn detail_cache_budget() -> u64 {
        detail::CACHE_BYTES
    }

    /// 타일 구성의 실제 중간 결과 합계와 캐시 상한을 함께 반영한다.
    pub fn detail_memory_estimate(
        meta: &RawMetadata,
        tiles: &[Tile],
        params: DevelopParams,
    ) -> Result<u64, GpuError> {
        detail::memory_estimate(meta, tiles, params)
    }

    /// 창이나 원본 없이 모든 디테일 셰이더 컴파일을 명시적으로 점검한다.
    pub fn prepare_detail(&self, ctx: &GpuContext) {
        self.detail
            .get_or_init(|| detail::Pipeline::new(ctx, self.output_format, &self.mask_layout));
    }

    /// 명세의 래스터 마스크 슬롯에 격자를 올린다. 격자가 `None`인 래스터 슬롯은 누락으로
    /// 보고 덮음 0으로 그린다(CPU 기준과 같음). 이후 렌더는 같은 래스터 참조의 명세만
    /// 허용하므로, 명세의 래스터 참조가 바뀌면 이 함수를 다시 불러야 한다.
    pub fn set_mask_rasters(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        masks: photo_core::masks::Masks,
        rasters: &[Option<&photo_core::raster_mask::RasterMask>; photo_core::masks::MASK_COUNT],
    ) -> Result<(), GpuError> {
        self.set_mask_rasters_tagged(ctx, targets, masks, rasters, 0)
    }

    /// [`Self::set_mask_rasters`]와 같되, 참조 주소와 다른 화면 전용 격자(칠하는 중인 초안)를
    /// 올렸음을 `tag`(0이 아닌 세대)로 표시한다. 출력 경로는 이 함수를 쓰지 않는다.
    pub fn set_mask_rasters_tagged(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        masks: photo_core::masks::Masks,
        rasters: &[Option<&photo_core::raster_mask::RasterMask>; photo_core::masks::MASK_COUNT],
        tag: u64,
    ) -> Result<(), GpuError> {
        let mut slot = targets
            .mask_rasters
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // 격자만 바꾸고 이미 올린 안내 영상은 그대로 옮긴다.
        let mut bindings =
            mask_raster::Bindings::new(ctx, &self.mask_layout, masks, rasters, slot.guide.clone())?;
        bindings.tag = tag;
        *slot = bindings;
        Ok(())
    }

    /// 텍스처·부분 대비·안개 제거의 안내 영상을 올린다. 같은 `Arc`를 다시 주면 아무 일도 하지 않는다.
    ///
    /// 안내 영상은 편집과 무관한 카메라 RGB 평균이므로 사진마다 한 번 만들어 모든 타깃이 공유한다.
    /// 국소 조절이 켜진 명세는 이것이 준비되지 않으면 렌더를 거부한다.
    pub fn set_guide(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        guide: &std::sync::Arc<photo_core::guide::Guide>,
    ) -> Result<(), GpuError> {
        let key = std::sync::Arc::as_ptr(guide) as usize;
        let mut slot = targets
            .mask_rasters
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.guide.key == key {
            return Ok(());
        }
        let textures = mask_raster::GuideTextures::new(ctx, guide, key)?;
        slot.replace_guide(ctx, &self.mask_layout, textures);
        Ok(())
    }

    /// 할당 전에 렌즈/CFA halo 포함 업로드 바이트를 계산한다.
    pub fn upload_byte_estimate(
        frame: &RawFrame,
        tile: Tile,
        params: DevelopParams,
    ) -> Result<u64, GpuError> {
        let region = if params.lens.is_identity() {
            Tile {
                width: tile.width * params.effective_scale(),
                height: tile.height * params.effective_scale(),
                ..tile
            }
        } else {
            lens_region(&frame.metadata, params, tile)?
        };
        let left = region.x.saturating_sub(HALO);
        let top = region.y.saturating_sub(HALO);
        let right = (region.x + region.width + HALO).min(frame.metadata.sensor_width);
        let bottom = (region.y + region.height + HALO).min(frame.metadata.sensor_height);
        Ok(u64::from(right.saturating_sub(left))
            * u64::from(bottom.saturating_sub(top))
            * if frame.channels() == 1 { 2 } else { 8 })
    }
    /// 렌즈 역매핑 영역과 CFA halo만 올린다. 중립 경로는 기존 업로드를 그대로 사용한다.
    pub fn upload_for_params(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        tile: Tile,
        params: DevelopParams,
    ) -> Result<SensorUpload, GpuError> {
        if params.lens.is_identity() {
            self.upload_with(ctx, frame, tile, params.effective_scale(), &params.spots)
        } else {
            let region = lens_region(&frame.metadata, params, tile)?;
            self.upload_with(ctx, frame, region, 1, &params.spots)
        }
    }
    /// 셰이더를 컴파일하고 파이프라인을 만든다.
    pub fn new(ctx: &GpuContext) -> Self {
        Self::with_output(ctx, false)
    }

    /// TIFF 전용 선형 RGBA32Float 경로. 기존 현상 수학 뒤 전달 함수만 생략한다.
    pub fn new_linear(ctx: &GpuContext) -> Self {
        Self::with_output(ctx, true)
    }

    /// 공통 셰이더에 출력 저장 형식과 마지막 전달 함수만 선택한다.
    fn with_output(ctx: &GpuContext, linear: bool) -> Self {
        Self::with_source(ctx, linear, detail::neutral_source())
    }

    /// 호환 테스트는 동결한 이전 셰이더를 같은 바인딩으로 실행한다.
    #[cfg(test)]
    fn legacy(ctx: &GpuContext, linear: bool) -> Self {
        Self::with_source(
            ctx,
            linear,
            include_str!("../shaders/develop_legacy.wgsl").to_owned(),
        )
    }

    /// 출력 형식별 공통 레이아웃과 명시적 소스의 파이프라인을 만든다.
    fn with_source(ctx: &GpuContext, linear: bool, source: String) -> Self {
        let output_format = if linear {
            wgpu::TextureFormat::Rgba32Float
        } else {
            OUTPUT_FORMAT
        };
        let source = if linear {
            source
                .replace("rgba8unorm", "rgba32float")
                .replace("linear_to_srgb(srgb_linear.r)", "srgb_linear.r")
                .replace("linear_to_srgb(srgb_linear.g)", "srgb_linear.g")
                .replace("linear_to_srgb(srgb_linear.b)", "srgb_linear.b")
                .replace("encode_output(srgb_linear.r)", "srgb_linear.r")
                .replace("encode_output(srgb_linear.g)", "srgb_linear.g")
                .replace("encode_output(srgb_linear.b)", "srgb_linear.b")
        } else {
            source.to_owned()
        };
        let device = ctx.device();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop bind group layout"),
            entries: &[
                // 0: 파라미터 유니폼
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 1: CFA 패턴
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 2: 블랙 레벨 패턴
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 3: 센서 텍스처 (단일 채널 16비트 정수)
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // 4: 출력 텍스처
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: output_format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });

        let empty_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop unused group"),
            entries: &[],
        });
        let empty_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("develop unused group"),
            layout: &empty_layout,
            entries: &[],
        });
        let mask_layout = mask_raster::layout(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("develop pipeline layout"),
            bind_group_layouts: &[&layout, &empty_layout, &mask_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("develop pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            pipeline,
            layout,
            mask_layout,
            empty_group,
            output_format,
            detail: std::sync::OnceLock::new(),
        }
    }

    /// 센서 데이터를 GPU에 올린다.
    ///
    /// 업로드와 렌더링을 분리한 이유는 **슬라이더를 끌 때 센서는 바뀌지 않기**
    /// 때문이다. 파라미터만 바뀌는 반복 렌더링에서 매번 센서를 다시 올리면 업로드가
    /// 16ms 예산을 전부 잡아먹는다. 한 번 올려 두고 커널만 다시 실행하는 것이
    /// 실제 편집 동작이며, 성능 측정도 그 형태로 해야 의미가 있다.
    ///
    /// `tile`과 `scale`로부터 필요한 센서 영역을 계산해 그만큼만 올린다. 센서 전체를
    /// 올리지 않는 이유는 대형 센서가 텍스처 한계를 넘기 때문이다 — 실측 결과
    /// Leica SL2의 센서 폭은 8424인데 소프트웨어 렌더러의 한계는 8192다.
    pub fn upload(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        tile: Tile,
        scale: u32,
    ) -> Result<SensorUpload, GpuError> {
        self.upload_with(ctx, frame, tile, scale, &Default::default())
    }

    /// [`upload`](Self::upload)에 점 제거를 더한다. 영역에 걸치는 점이 있으면 사본을 만들어 고친다.
    pub fn upload_with(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        tile: Tile,
        scale: u32,
        spots: &photo_core::spots::Spots,
    ) -> Result<SensorUpload, GpuError> {
        let meta = &frame.metadata;
        let max_dim = ctx.max_texture_dimension();
        let scale = scale.max(1);

        if tile.width == 0 || tile.height == 0 {
            return Err(GpuError::ExceedsLimits {
                what: "타일 크기가 0".to_string(),
                requested: 0,
                limit: max_dim,
            });
        }

        // 출력 픽셀 수와 센서 범위는 축소 배율만큼 차이가 난다.
        let sensor_span_x = tile.width.saturating_mul(scale);
        let sensor_span_y = tile.height.saturating_mul(scale);

        let src_x = tile.x.saturating_sub(HALO);
        let src_y = tile.y.saturating_sub(HALO);
        let src_right = (tile.x + sensor_span_x + HALO).min(meta.sensor_width);
        let src_bottom = (tile.y + sensor_span_y + HALO).min(meta.sensor_height);

        // 타일이 센서 밖을 가리키면 업로드할 것이 없다.
        if src_right <= src_x || src_bottom <= src_y {
            return Err(GpuError::ExceedsLimits {
                what: "타일이 센서 범위를 벗어남".to_string(),
                requested: tile.x + sensor_span_x,
                limit: meta.sensor_width,
            });
        }

        let src_w = src_right - src_x;
        let src_h = src_bottom - src_y;
        let src_dim = src_w.max(src_h);
        if src_dim > max_dim {
            return Err(GpuError::ExceedsLimits {
                what: "타일이 덮는 센서 영역".to_string(),
                requested: src_dim,
                limit: max_dim,
            });
        }

        let device = ctx.device();
        let queue = ctx.queue();

        // 채널 수에 따라 텍스처 포맷이 갈린다. wgpu에 3채널 정수 포맷이 없으므로
        // 3채널 입력은 4채널로 넓혀 올린다 — 남는 성분은 셰이더가 읽지 않는다.
        let channels = frame.channels().max(1);
        let texture_channels: u32 = if channels == 1 { 1 } else { 4 };

        // 성분 수가 채널 수와 같으면 센서 버퍼를 **그대로** 올린다.
        //
        // `write_texture`는 `offset`과 `bytes_per_row`로 원본 버퍼의 부분 사각형을
        // 표현할 수 있다. 타일이 행 중간에서 시작하더라도 offset이 그 지점을 가리키고
        // bytes_per_row가 원본 stride를 알려주므로 잘라 담은 사본이 필요 없다.
        // 이 사본이 업로드 시간의 대부분이었다 — 4채널 4032x3024에서 90ms,
        // 베이어 4100x4100 타일에서 16ms로 실제 전송(3.4ms)의 다섯 배였다.
        //
        // 3채널만 예외다. 4채널로 넓히는 것은 성분 배치가 달라지는 일이라
        // 사본 없이는 불가능하다.
        let patches = if spots.is_empty() {
            Vec::new()
        } else {
            spot_patch::patches(frame, spots, (src_x, src_y, src_w, src_h))
        };
        let zero_copy = channels == texture_channels && patches.is_empty();

        let mut packed: Vec<u16> = Vec::new();
        if !zero_copy {
            // 남는 성분은 0으로 남긴다. 미리 0으로 채워 두면 픽셀마다 그 성분을
            // 따로 쓰지 않아도 되고, 안쪽 루프가 `copy_from_slice` 하나로 줄어든다.
            // 요소 단위 `push`로 채우던 방식은 4100x3213 3채널에서 98ms를 썼다.
            let take = channels.min(texture_channels) as usize;
            let out_row_len = src_w as usize * texture_channels as usize;
            packed = vec![0u16; out_row_len * src_h as usize];
            for (dy, out_row) in packed.chunks_exact_mut(out_row_len).enumerate() {
                let row = frame.row(src_y + dy as u32).expect("센서 높이 범위 안");
                let src = &row[(src_x * channels) as usize..(src_right * channels) as usize];
                if take == 3 && texture_channels == 4 {
                    // 실제로 발생하는 유일한 조합이다(LibRaw 3층 센서 → 4성분 텍스처).
                    // 청크 크기를 상수로 알려 주면 컴파일러가 3→4 성분 재배치를
                    // 벡터화한다. 런타임 변수로 두면 픽셀당 6바이트씩 옮기는
                    // 스칼라 루프가 남는다.
                    let out_pixels = out_row.as_chunks_mut::<4>().0;
                    let in_pixels = src.as_chunks::<3>().0;
                    for (dst, pixel) in out_pixels.iter_mut().zip(in_pixels) {
                        dst[0] = pixel[0];
                        dst[1] = pixel[1];
                        dst[2] = pixel[2];
                    }
                } else {
                    for (dst, pixel) in out_row
                        .chunks_exact_mut(texture_channels as usize)
                        .zip(src.chunks_exact(channels as usize))
                    {
                        dst[..take].copy_from_slice(&pixel[..take]);
                    }
                }
            }
        }

        if !patches.is_empty() {
            spot_patch::apply(
                frame,
                &patches,
                &mut packed,
                (src_x, src_y),
                (src_w, src_h),
                texture_channels as usize,
            );
        }
        // 원본을 그대로 올릴 때는 타일의 왼쪽 위 픽셀이 놓인 바이트를 offset으로 준다.
        // 슬라이스는 프레임 전체를 넘긴다 — 마지막 행이 버퍼 끝에서 잘리지 않는지는
        // wgpu가 검증한다.
        let (source, offset, bytes_per_row) = if zero_copy {
            let (offset, bytes_per_row) = zero_copy_layout(src_x, src_y, frame.stride(), channels);
            (bytemuck_u16(frame.data()), offset, bytes_per_row)
        } else {
            (bytemuck_u16(&packed), 0, src_w * texture_channels * 2)
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sensor tile"),
            size: wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if texture_channels == 1 {
                wgpu::TextureFormat::R16Uint
            } else {
                wgpu::TextureFormat::Rgba16Uint
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source,
            wgpu::TexelCopyBufferLayout {
                offset,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(src_h),
            },
            wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
        );

        Ok(SensorUpload {
            texture,
            origin: (src_x, src_y),
            size: (src_w, src_h),
            channels,
        })
    }

    /// 반복 렌더링용 상주 자원을 만든다.
    ///
    /// 타일마다 출력 텍스처·유니폼·바인드 그룹을 **한 번만** 만들어 들고 있는다.
    /// 왜 그래야 하는지는 [`DevelopTargets`]의 설명에 있다.
    ///
    /// `tiles`와 `uploads`는 같은 길이여야 하며 순서가 대응해야 한다. `tiles[i]`의
    /// 완성 출력을 별도 텍스처로 복사해 작업 스레드의 다음 렌더와 표시 읽기를 분리한다.
    pub fn snapshot_targets(
        &self,
        ctx: &GpuContext,
        source: &DevelopTargets,
    ) -> Result<DevelopTargets, GpuError> {
        let tiles: Vec<_> = source.tiles.iter().map(|t| t.tile).collect();
        // 표시 전용 타깃은 큰 센서 업로드의 수명을 연장하지 않는다. 렌더 재사용은 명시적으로 거부한다.
        let dummy = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("display-only sensor placeholder"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let uploads: Vec<_> = source
            .tiles
            .iter()
            .map(|_| SensorUpload {
                texture: dummy.clone(),
                origin: (0, 0),
                size: (1, 1),
                channels: 1,
            })
            .collect();
        let mut targets = self.create_targets(ctx, &source.metadata, &tiles, &uploads)?;
        targets.display_only = true;
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("preview publication"),
            });
        for (src, dst) in source.tiles.iter().zip(&targets.tiles) {
            encoder.copy_texture_to_texture(
                src.output.as_image_copy(),
                dst.output.as_image_copy(),
                src.output.size(),
            );
        }
        let submission = ctx.queue().submit([encoder.finish()]);
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|e| GpuError::DeviceUnavailable(e.to_string()))?;
        Ok(targets)
    }

    /// `x`/`y`는 센서 좌표, `width`/`height`는 출력 픽셀 수다.
    pub fn create_targets(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        tiles: &[Tile],
        uploads: &[SensorUpload],
    ) -> Result<DevelopTargets, GpuError> {
        if tiles.len() != uploads.len() {
            return Err(GpuError::DeviceUnavailable(format!(
                "타일 수({})와 업로드 수({})가 다릅니다",
                tiles.len(),
                uploads.len()
            )));
        }

        let device = ctx.device();

        // CFA와 블랙 패턴은 이미지 전체가 공유한다. 타일마다 같은 값이라 하나만 만든다.
        let (cfa_size, cfa_cells) = flatten_cfa(&meta.cfa);
        let (black_size, black_cells) = black_pattern_cells(meta);

        let cfa_buffer = create_init_buffer(
            device,
            "cfa pattern",
            bytemuck_u32(&cfa_cells),
            wgpu::BufferUsages::STORAGE,
        );
        let black_buffer = create_init_buffer(
            device,
            "black pattern",
            bytemuck_f32(&black_cells),
            wgpu::BufferUsages::STORAGE,
        );

        let mut targets = Vec::with_capacity(tiles.len());
        for (tile, upload) in tiles.iter().zip(uploads) {
            if tile.width == 0 || tile.height == 0 {
                return Err(GpuError::ExceedsLimits {
                    what: "타일 크기가 0".to_string(),
                    requested: 0,
                    limit: ctx.max_texture_dimension(),
                });
            }

            let output = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("develop output"),
                size: wgpu::Extent3d {
                    width: tile.width,
                    height: tile.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.output_format,
                // TEXTURE_BINDING은 화면에 그릴 때 필요하다. 서피스 포맷이 출력
                // 포맷과 달라 복사할 수 없으므로, 렌더 패스에서 이 텍스처를 표본으로
                // 읽는다 ([`crate::surface::BlitPipeline`]).
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });

            // 유니폼은 프레임마다 `queue.write_buffer`로 갱신하므로 COPY_DST가 필요하다.
            // 버퍼를 다시 만드는 것보다 내용만 덮어쓰는 편이 할당을 없앤다.
            let params = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("develop params"),
                size: std::mem::size_of::<ShaderParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });

            let sensor_view = upload
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());

            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("develop bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: cfa_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: black_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&sensor_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&output_view),
                    },
                ],
            });

            targets.push(TileTarget {
                tile: *tile,
                output,
                params,
                bind_group,
                source_origin: upload.origin,
                source_size: upload.size,
                channels: upload.channels,
                sensor: upload.texture.clone(),
            });
        }

        Ok(DevelopTargets {
            tiles: targets,
            cfa_size,
            black_size,
            _cfa: cfa_buffer,
            _black: black_buffer,
            detail_cache: std::sync::Mutex::new(detail::Cache::default()),
            mask_rasters: std::sync::Mutex::new(mask_raster::Bindings::new(
                ctx,
                &self.mask_layout,
                Default::default(),
                &[None; photo_core::masks::MASK_COUNT],
                mask_raster::GuideTextures::neutral(ctx),
            )?),
            metadata: meta.clone(),
            display_only: false,
        })
    }

    /// 모든 타일을 **하나의 제출**로 렌더링하고 GPU 완료까지 기다린다.
    ///
    /// 슬라이더 조작 한 번이 이 호출 하나에 대응한다. 타일별로 제출하고 기다리면
    /// 프레임당 CPU↔GPU 왕복이 타일 수만큼 생기는데, 실측에서 그것이 지연의 대부분을
    /// 차지했다([`DevelopTargets`] 참고). 한 프레임은 한 번만 동기화해야 한다.
    ///
    /// 결과는 GPU 텍스처에 남는다. CPU가 픽셀을 봐야 할 때만 [`Self::read_frame`]을
    /// 부른다. 실제 에디터는 결과를 화면 서피스에 그리므로 리드백이 없다.
    pub fn render_frame(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        params: DevelopParams,
        targets: &DevelopTargets,
    ) -> Result<(), GpuError> {
        self.render_frame_cancellable(ctx, meta, params, targets, &|| false)
    }

    /// 타일 경계마다 취소를 확인한다. 실패한 중간 캐시는 공개하지 않는다.
    pub fn render_frame_cancellable(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        params: DevelopParams,
        targets: &DevelopTargets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), GpuError> {
        if targets.display_only {
            return Err(GpuError::DeviceUnavailable(
                "표시 전용 출력에는 현상할 수 없습니다.".into(),
            ));
        }
        if !same_source_metadata(meta, &targets.metadata) {
            return Err(GpuError::DeviceUnavailable(
                "원본 메타데이터가 바뀌어 타깃을 다시 준비해야 합니다.".into(),
            ));
        }
        if cancelled() {
            return Err(GpuError::DeviceUnavailable("현상 취소됨".into()));
        }
        if params.needs_guide() && !targets.guide_ready() {
            return Err(GpuError::DeviceUnavailable(
                "텍스처·부분 대비·안개 제거에 필요한 안내 영상이 준비되지 않았습니다.".into(),
            ));
        }
        let masks = targets.mask_group(params.masks)?;
        if !params.denoise.is_identity() || !params.sharpen.is_identity() {
            let pipeline = self
                .detail
                .get_or_init(|| detail::Pipeline::new(ctx, self.output_format, &self.mask_layout));
            return pipeline.render(ctx, meta, params, targets, &masks, cancelled);
        }
        self.render_direct(ctx, meta, params, targets, &masks)
    }

    /// 중립/이전 기준 셰이더는 중간 디테일 자원 없이 직접 실행한다.
    fn render_direct(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        params: DevelopParams,
        targets: &DevelopTargets,
        masks: &wgpu::BindGroup,
    ) -> Result<(), GpuError> {
        let device = ctx.device();
        let queue = ctx.queue();

        // 바뀐 것은 파라미터뿐이다. 버퍼 내용만 덮어쓴다.
        for target in &targets.tiles {
            if !params.lens.is_identity() {
                let region = lens_region(meta, params, target.tile)?;
                let left = region.x.saturating_sub(HALO);
                let top = region.y.saturating_sub(HALO);
                let right = (region.x + region.width + HALO).min(meta.sensor_width);
                let bottom = (region.y + region.height + HALO).min(meta.sensor_height);
                if left < target.source_origin.0
                    || top < target.source_origin.1
                    || right > target.source_origin.0 + target.source_size.0
                    || bottom > target.source_origin.1 + target.source_size.1
                {
                    return Err(GpuError::DeviceUnavailable(
                        "렌즈 값이 바뀌어 센서 영역을 다시 준비해야 합니다.".into(),
                    ));
                }
            }
            let shader_params = build_shader_params(meta, targets, target, params);
            queue.write_buffer(&target.params, 0, as_bytes(&shader_params));
        }

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            // 패스를 타일마다 열지 않고 하나로 둔다. 바인드 그룹만 바꿔 가며
            // 디스패치하면 패스 경계 비용이 사라진다.
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("develop pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(1, &self.empty_group, &[]);
            pass.set_bind_group(mask_raster::GROUP, masks, &[]);
            for target in &targets.tiles {
                pass.set_bind_group(0, &target.bind_group, &[]);
                pass.dispatch_workgroups(
                    target.tile.width.div_ceil(WORKGROUP_SIZE),
                    target.tile.height.div_ceil(WORKGROUP_SIZE),
                    1,
                );
            }
        }

        queue.submit(Some(encoder.finish()));

        // 프레임당 동기화 한 번. 측정을 정직하게 하려면 GPU가 실제로 끝난 시점을
        // 기다려야 한다. 기다리지 않으면 제출에 걸린 CPU 시간만 재게 된다.
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|e| GpuError::DeviceUnavailable(format!("GPU 대기 실패: {e:?}")))?;

        Ok(())
    }

    /// 마지막 결과의 바이트를 읽는다. 기본은 RGBA8, new_linear는 little-endian RGBA32Float다.
    ///
    /// 반환 순서는 [`Self::create_targets`]에 넘긴 타일 순서와 같고, 각 벡터의 길이는
    /// 기본은 `tile.width * tile.height * 4`, 선형 출력은 픽셀당 16바이트다.
    ///
    /// **이 함수는 반복 렌더링 경로에 두지 않는다.** PNG 저장처럼 CPU가 결과를 봐야
    /// 할 때만 부른다. 리드백은 GPU→CPU 전송과 매핑 대기를 수반해 프레임 예산을
    /// 잡아먹으며, 화면에 그리는 실제 앱에는 존재하지 않는 비용이다.
    pub fn read_frame(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
    ) -> Result<Vec<Vec<u8>>, GpuError> {
        let device = ctx.device();
        let queue = ctx.queue();

        // wgpu의 버퍼 복사는 행 바이트 수가 256의 배수여야 한다. 타일 폭이 그에
        // 맞지 않으면 패딩된 버퍼로 받아 CPU에서 잘라낸다.
        let mut staging = Vec::with_capacity(targets.tiles.len());
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });

        for target in &targets.tiles {
            let unpadded_row = target.tile.width
                * if self.output_format == OUTPUT_FORMAT {
                    4
                } else {
                    16
                };
            let padded_row = unpadded_row.div_ceil(256) * 256;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("develop readback"),
                size: u64::from(padded_row) * u64::from(target.tile.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target.output,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_row),
                        rows_per_image: Some(target.tile.height),
                    },
                },
                wgpu::Extent3d {
                    width: target.tile.width,
                    height: target.tile.height,
                    depth_or_array_layers: 1,
                },
            );

            staging.push((buffer, unpadded_row, padded_row, target.tile.height));
        }

        queue.submit(Some(encoder.finish()));

        // 모든 버퍼의 매핑을 먼저 요청하고 **한 번만** 기다린다. 버퍼마다 기다리면
        // 왕복이 타일 수만큼 늘어난다.
        let mut receivers = Vec::with_capacity(staging.len());
        for (buffer, ..) in &staging {
            let (tx, rx) = std::sync::mpsc::channel();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                // 수신 측이 사라졌다면 알릴 곳이 없으므로 오류를 무시한다.
                let _ = tx.send(r);
            });
            receivers.push(rx);
        }
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|e| GpuError::DeviceUnavailable(format!("GPU 대기 실패: {e:?}")))?;

        let mut out = Vec::with_capacity(staging.len());
        for (rx, (buffer, unpadded_row, padded_row, height)) in receivers.into_iter().zip(&staging)
        {
            rx.recv()
                .map_err(|e| GpuError::DeviceUnavailable(format!("결과 대기 실패: {e}")))?
                .map_err(|e| GpuError::DeviceUnavailable(format!("버퍼 매핑 실패: {e}")))?;

            let slice = buffer.slice(..);
            let mapped = slice.get_mapped_range();
            let mut pixels = Vec::with_capacity(*unpadded_row as usize * *height as usize);
            for y in 0..*height {
                let start = y as usize * *padded_row as usize;
                pixels.extend_from_slice(&mapped[start..start + *unpadded_row as usize]);
            }
            drop(mapped);
            buffer.unmap();
            out.push(pixels);
        }

        Ok(out)
    }

    /// 센서 타일을 현상해 선택한 출력 형식의 원시 바이트를 반환한다.
    ///
    /// 픽셀당 기본 RGBA8은 4바이트, new_linear의 RGBA32Float는 16바이트다. `upload` 영역이
    /// 이 타일을 덮어야 하며, 그렇지 않으면 범위 밖 표본이 0으로 처리되어 경계가
    /// 어두워진다.
    ///
    /// 자원을 매번 만들고 결과를 곧바로 읽어오므로 **한 번만 그릴 때** 쓴다. 파라미터를
    /// 바꿔 반복 렌더링할 때는 [`Self::create_targets`]와 [`Self::render_frame`]을
    /// 써야 한다.
    pub fn render(
        &self,
        ctx: &GpuContext,
        upload: &SensorUpload,
        meta: &RawMetadata,
        params: DevelopParams,
        tile: Tile,
    ) -> Result<Vec<u8>, GpuError> {
        let targets = self.create_targets(
            ctx,
            meta,
            std::slice::from_ref(&tile),
            std::slice::from_ref(upload),
        )?;
        self.render_frame(ctx, meta, params, &targets)?;
        let mut tiles = self.read_frame(ctx, &targets)?;
        Ok(tiles.pop().expect("타일 하나를 요청했으므로 결과가 하나"))
    }

    /// 업로드와 렌더링을 한 번에 수행한다.
    ///
    /// 한 번만 그릴 때 쓰는 편의 함수다. 파라미터를 바꿔 반복 렌더링할 때는
    /// [`Self::upload`]와 [`Self::render`]를 나눠 써야 한다.
    pub fn render_tile(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        params: DevelopParams,
        tile: Tile,
    ) -> Result<Vec<u8>, GpuError> {
        if params.needs_guide() {
            // 한 번만 그리는 편의 경로는 프레임이 있으므로 안내 영상도 여기서 만든다.
            return self.render_tile_cancellable(ctx, frame, params, tile, &|| false);
        }
        let upload = self.upload_for_params(ctx, frame, tile, params)?;
        self.render(ctx, &upload, &frame.metadata, params, tile)
    }

    /// 출력 작업은 디테일 하위 타일 사이에도 취소를 전달하고 성공한 바이트만 반환한다.
    pub fn render_tile_cancellable(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        params: DevelopParams,
        tile: Tile,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, GpuError> {
        self.render_tile_with_masks(
            ctx,
            frame,
            params,
            tile,
            &[None; photo_core::masks::MASK_COUNT],
            cancelled,
        )
    }

    /// 래스터 마스크 격자를 함께 받아 한 타일을 현상한다. 격자 규칙은
    /// [`Self::set_mask_rasters`]와 같다.
    pub fn render_tile_with_masks(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        params: DevelopParams,
        tile: Tile,
        rasters: &[Option<&photo_core::raster_mask::RasterMask>; photo_core::masks::MASK_COUNT],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, GpuError> {
        if cancelled() {
            return Err(GpuError::DeviceUnavailable("현상 취소됨".into()));
        }
        let upload = self.upload_for_params(ctx, frame, tile, params)?;
        let targets = self.create_targets(ctx, &frame.metadata, &[tile], &[upload])?;
        if params.masks.has_raster() {
            self.set_mask_rasters(ctx, &targets, params.masks, rasters)?;
        }
        if params.needs_guide() {
            let guide = std::sync::Arc::new(photo_core::guide::Guide::from_frame(frame));
            self.set_guide(ctx, &targets, &guide)?;
        }
        self.render_frame_cancellable(ctx, &frame.metadata, params, &targets, cancelled)?;
        if cancelled() {
            return Err(GpuError::DeviceUnavailable("현상 취소됨".into()));
        }
        Ok(self.read_frame(ctx, &targets)?.remove(0))
    }

    /// 주어진 축소 배율에서 안전한 최대 출력 타일 한 변 길이.
    ///
    /// 출력 타일이 덮는 센서 범위는 배율만큼 넓어지므로, 배율을 무시하고 타일 크기를
    /// 정하면 텍스처 한계를 넘는다. 실제로 그 실수를 한 번 했다 — 배율 6에서 출력
    /// 1380px 타일이 센서 8280px를 요구해 한계 8192를 넘었다.
    pub fn max_output_tile(ctx: &GpuContext, scale: u32) -> u32 {
        let scale = scale.max(1);
        let usable = ctx.max_texture_dimension().saturating_sub(2 * HALO);
        (usable / scale).max(1)
    }

    /// 이 디바이스가 처리할 수 있는 센서의 최대 한 변 길이.
    pub fn max_sensor_dimension(ctx: &GpuContext) -> u32 {
        ctx.max_texture_dimension()
    }
}

/// 화이트밸런스 계수를 녹색 기준으로 정규화한다.
///
/// 카메라가 기록하는 값은 정규화되어 있지 않다 — 실측에서 Canon은
/// `[1879, 1024, 1805, 1024]`처럼 1024 단위 정수로 나왔다. 그대로 곱하면 이미지가
/// 완전히 날아가므로 녹색을 1.0으로 맞춘다.
///
/// 녹색이 0이거나 유한하지 않으면 보정을 포기하고 전부 1.0을 쓴다. 잘못된 계수로
/// 검은 이미지를 내는 것보다 화이트밸런스가 틀린 이미지를 내는 편이 진단에 낫다.
fn normalized_wb(multipliers: &[f32; 4]) -> [f32; 4] {
    let g = multipliers[1];
    if !g.is_finite() || g <= 0.0 {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let mut out = [1.0f32; 4];
    for i in 0..4 {
        let m = multipliers[i] / g;
        out[i] = if m.is_finite() && m > 0.0 { m } else { 1.0 };
    }
    out
}

/// 초기 데이터를 담은 GPU 버퍼를 만든다.
fn create_init_buffer(
    device: &wgpu::Device,
    label: &str,
    data: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage,
    })
}

/// `u16` 슬라이스를 바이트로 본다.
/// 센서 버퍼를 사본 없이 올릴 때 넘길 `(offset, bytes_per_row)`를 계산한다.
///
/// `write_texture`는 이 두 값으로 원본 버퍼 안의 **부분 사각형**을 가리킨다.
/// `offset`은 타일 왼쪽 위 픽셀이 놓인 바이트 위치이고, `bytes_per_row`는 원본
/// 행 간격이다. 둘 중 하나만 틀려도 이미지가 밀리거나 기울어지므로 따로 검증한다.
///
/// `stride`와 `channels`는 u16 **요소** 단위이므로 바이트로 바꾸려면 2를 곱한다.
fn zero_copy_layout(src_x: u32, src_y: u32, stride: u32, channels: u32) -> (u64, u32) {
    let x_elements = u64::from(src_x) * u64::from(channels);
    let offset = (u64::from(src_y) * u64::from(stride) + x_elements) * 2;
    (offset, stride * 2)
}

fn bytemuck_u16(data: &[u16]) -> &[u8] {
    // SAFETY: u16은 POD이며 정렬이 더 엄격한 타입에서 덜 엄격한 u8로 보는 것은
    // 항상 안전하다. 길이는 요소 수 * 2다.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

/// `u32` 슬라이스를 바이트로 본다.
fn bytemuck_u32(data: &[u32]) -> &[u8] {
    // SAFETY: bytemuck_u16과 동일한 근거.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

/// `f32` 슬라이스를 바이트로 본다.
fn bytemuck_f32(data: &[f32]) -> &[u8] {
    // SAFETY: bytemuck_u16과 동일한 근거.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::raw_frame::{ActiveArea, BlackLevel, BlackPattern, ColorCalibration};

    thread_local! {
        /// 검사에서 CFA 색별 블랙 접기를 끄고 위치별 조회 경로로 다시 계산한다.
        pub(super) static NO_BLACK_FOLD: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }

    /// 주어진 CFA·블랙 패턴을 가진 작은 합성 프레임.
    fn black_frame(cfa: CfaPattern, pattern: BlackPattern, per_channel: [u32; 4]) -> RawFrame {
        let (width, height) = (96, 72);
        let metadata = RawMetadata {
            make: "Test".into(),
            model: "black-fold".into(),
            orientation: photo_core::orientation::Orientation::NORMAL,
            sensor_width: width,
            sensor_height: height,
            active_area: ActiveArea {
                left: 0,
                top: 0,
                width,
                height,
            },
            cfa,
            colors: 3,
            black_level: BlackLevel {
                global: 0,
                per_channel,
                pattern: Some(pattern),
            },
            white_level: 16383,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [1.9, 1., 1.6, 1.],
                reference_multipliers: [1.; 4],
                rgb_from_camera: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            },
            thumbnail: None,
        };
        let data = (0..width * height)
            .map(|i| (3000 + i.wrapping_mul(7919) % 13000) as u16)
            .collect();
        RawFrame::new(metadata, data, width).unwrap()
    }

    /// RGGB 베이어 패턴.
    fn rggb() -> CfaPattern {
        CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ])
    }

    /// CFA 색마다 값이 하나인 패턴만 접고, 두 녹색이 다르거나 색 분리 입력이면 접지 않는다.
    #[test]
    fn cfa_black_fold_accepts_only_color_determined_patterns() {
        let dji = BlackPattern::new(2, 2, vec![3198, 3193, 3193, 3198]).unwrap();
        let frame = black_frame(rggb(), dji.clone(), [0, 1, 2, 0]);
        assert_eq!(cfa_black_fold(&frame.metadata), Some((3193, [5, 1, 7, 0])));
        assert_eq!(black_pattern_cells(&frame.metadata).0, [0, 0]);
        assert_eq!(effective_black_scalar(&frame.metadata), 3193.);
        assert_eq!(
            effective_black_per_channel(&frame.metadata),
            [5., 1., 7., 0.]
        );
        // 4x4 패턴도 CFA 색으로 결정되면 접는다.
        let tiled = BlackPattern::new(4, 4, [10, 20, 20, 30].repeat(4)).unwrap();
        let tiled = BlackPattern::new(
            4,
            4,
            (0..16)
                .map(|i| tiled.values()[(i / 4 % 2) * 2 + i % 4 % 2])
                .collect(),
        )
        .unwrap();
        assert_eq!(
            cfa_black_fold(&black_frame(rggb(), tiled, [0; 4]).metadata),
            Some((10, [0, 10, 20, 0]))
        );
        let split_green = BlackPattern::new(2, 2, vec![600, 601, 602, 600]).unwrap();
        assert_eq!(
            cfa_black_fold(&black_frame(rggb(), split_green, [0; 4]).metadata),
            None
        );
        let odd = BlackPattern::new(1, 3, vec![5, 6, 7]).unwrap();
        assert_eq!(
            cfa_black_fold(&black_frame(rggb(), odd, [0; 4]).metadata),
            None
        );
        assert_eq!(
            cfa_black_fold(&black_frame(CfaPattern::NoCfa, dji.clone(), [0; 4]).metadata),
            None
        );
        let huge = BlackPattern::new(2, 2, vec![(1 << 24) + 1, 1, 1, (1 << 24) + 1]).unwrap();
        assert_eq!(
            cfa_black_fold(&black_frame(rggb(), huge, [0; 4]).metadata),
            None
        );
        // 비용 모델도 접힌 패턴을 스칼라와 같이 본다.
        assert_eq!(
            crate::tiling::RenderCost::of(&frame.metadata).ms_per_megapixel(),
            crate::tiling::RenderCost::of(
                &black_frame(rggb(), BlackPattern::new(2, 2, vec![7; 4]).unwrap(), [0; 4]).metadata
            )
            .ms_per_megapixel()
        );
    }

    /// 접은 결과가 위치별 조회 경로와 RGBA8·선형 출력, NR·선명화·배율에서 바이트 단위로 같다.
    #[test]
    fn cfa_black_fold_matches_positional_pixels() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let frames = [
            black_frame(
                rggb(),
                BlackPattern::new(2, 2, vec![3198, 3193, 3193, 3198]).unwrap(),
                [0, 0, 0, 0],
            ),
            black_frame(
                rggb(),
                BlackPattern::new(2, 2, vec![510, 500, 500, 490]).unwrap(),
                [3, 1, 0, 0],
            ),
        ];
        let params = [
            DevelopParams::default(),
            DevelopParams {
                scale: 2,
                exposure_ev: 0.4,
                denoise: photo_core::denoise::Denoise::new([0.5, 0.4, 0.6]).unwrap(),
                sharpen: photo_core::sharpen::Sharpen::new([0.6, 1., 0.]).unwrap(),
                ..Default::default()
            },
        ];
        for linear in [false, true] {
            let pipeline = DevelopPipeline::with_output(&ctx, linear);
            for frame in &frames {
                assert!(cfa_black_fold(&frame.metadata).is_some());
                for p in params {
                    let scale = p.scale.max(1);
                    let tile = crate::Tile {
                        x: 0,
                        y: 0,
                        width: 96 / scale,
                        height: 72 / scale,
                    };
                    let folded = pipeline.render_tile(&ctx, frame, p, tile).unwrap();
                    NO_BLACK_FOLD.with(|f| f.set(true));
                    let positional = pipeline.render_tile(&ctx, frame, p, tile);
                    NO_BLACK_FOLD.with(|f| f.set(false));
                    assert_eq!(folded, positional.unwrap(), "linear={linear} scale={scale}");
                }
            }
        }
    }

    /// 원점 타일은 offset이 0이어야 한다.
    #[test]
    fn zero_copy_layout_starts_at_buffer_head_for_origin_tile() {
        let (offset, bpr) = zero_copy_layout(0, 0, 6000, 1);
        assert_eq!(offset, 0);
        // 행 간격은 원본 stride를 그대로 따른다 — 타일 폭이 아니다.
        assert_eq!(bpr, 12_000);
    }

    /// 행 중간에서 시작하는 타일은 x가 offset에 채널 수만큼 곱해져 들어가야 한다.
    #[test]
    fn zero_copy_layout_accounts_for_x_within_row() {
        // 4채널이면 x 한 칸이 4요소, 즉 8바이트다.
        let (offset, _) = zero_copy_layout(10, 0, 4032 * 4, 4);
        assert_eq!(offset, 10 * 4 * 2);
    }

    /// y는 원본 stride 단위로 건너뛰어야 한다. 타일 폭으로 곱하면 이미지가 기울어진다.
    #[test]
    fn zero_copy_layout_skips_whole_source_rows() {
        let stride = 6000;
        let (offset, bpr) = zero_copy_layout(0, 7, stride, 1);
        assert_eq!(offset, 7 * u64::from(stride) * 2);
        assert_eq!(bpr, stride * 2);
    }

    /// 가장 큰 프레임에서도 offset이 정확해야 한다.
    ///
    /// 1.4억 화소 4채널(12000x12000)의 마지막 행은 1.15GB 지점에 있다. 32비트에
    /// 담기기는 하지만 남는 여유가 4배도 되지 않아, 곱셈 순서 하나만 바뀌어도
    /// 위험해지는 자리다. u64로 계산해 그 걱정을 없앴고 이 테스트가 값을 고정한다.
    #[test]
    fn zero_copy_layout_is_exact_for_the_largest_frames() {
        let stride = 12_000 * 4;
        let (offset, bytes_per_row) = zero_copy_layout(0, 11_999, stride, 4);
        assert_eq!(offset, 11_999u64 * u64::from(stride) * 2);
        assert_eq!(bytes_per_row, stride * 2);
        // 32비트 여유가 얼마나 적은지 기록해 둔다 — 넘지 않는다는 사실 자체가 근거다.
        assert!(offset > u64::from(u32::MAX) / 8);
        assert!(offset < u64::from(u32::MAX));
    }

    /// 화이트밸런스 정규화가 녹색을 1.0으로 맞춰야 한다.
    #[test]
    fn wb_is_normalized_to_green() {
        // Canon 실측값.
        let wb = normalized_wb(&[1879.0, 1024.0, 1805.0, 1024.0]);
        assert!((wb[1] - 1.0).abs() < 1e-6);
        assert!((wb[0] - 1.8350).abs() < 1e-3);
        assert!((wb[2] - 1.7627).abs() < 1e-3);
    }

    /// 쓸 수 없는 계수는 1.0으로 대체해야 한다.
    #[test]
    fn unusable_wb_falls_back_to_neutral() {
        assert_eq!(normalized_wb(&[2.0, 0.0, 1.5, 0.0]), [1.0; 4]);
        assert_eq!(normalized_wb(&[2.0, f32::NAN, 1.5, 0.0]), [1.0; 4]);

        // 녹색은 정상이고 다른 채널만 이상한 경우, 그 채널만 1.0으로 둔다.
        let wb = normalized_wb(&[2.0, 1.0, 0.0, 0.0]);
        assert_eq!(wb[0], 2.0);
        assert_eq!(wb[2], 1.0);
    }

    /// 베이어와 X-Trans가 같은 표현으로 평탄화되어야 한다.
    #[test]
    fn cfa_patterns_flatten_uniformly() {
        let bayer = CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ]);
        let (size, cells) = flatten_cfa(&bayer);
        assert_eq!(size, [2, 2]);
        assert_eq!(cells, vec![0, 1, 1, 2]);

        let (size, cells) = flatten_cfa(&CfaPattern::XTrans([CfaColor::Green; 36]));
        assert_eq!(size, [6, 6]);
        assert_eq!(cells.len(), 36);
        assert!(cells.iter().all(|c| *c == 1));

        // CFA가 없는 경우에도 셰이더가 조회할 수 있는 유효한 패턴이 나와야 한다.
        let (size, cells) = flatten_cfa(&CfaPattern::Monochrome);
        assert_eq!(size, [1, 1]);
        assert_eq!(cells, vec![1]);
    }

    /// 유니폼 구조체가 셰이더 기대 크기와 맞아야 한다.
    ///
    /// WGSL의 vec4 정렬 때문에 `black_per_channel`이 16바이트 경계에서 시작해야
    /// 한다. 어긋나면 조용히 잘못된 값이 들어가므로 크기로 검사한다.
    #[test]
    fn shader_params_layout_is_aligned() {
        let size = size_of::<ShaderParams>();
        assert_eq!(size % 16, 0, "유니폼 구조체는 16바이트 배수여야 한다");
        // 스칼라·벡터 208바이트, HSL 96바이트, 카메라 곡선(vec4 × 33) 528바이트다.
        // 렌즈 32바이트·활성 영역 16바이트·노이즈/선명화 각 16바이트를 더한다.
        // 배열 원소는 16바이트 경계에 놓여야 하므로 vec3가 아니라 vec4를 쓴다.
        assert_eq!(
            size, 6672,
            "필드 구성이 바뀌었다 — 셰이더의 `Params`와 함께 확인할 것"
        );
    }

    /// 타일 픽셀 수 계산이 u32 곱셈 오버플로 없이 이루어져야 한다.
    #[test]
    fn tile_pixel_count_does_not_overflow() {
        let tile = Tile {
            x: 0,
            y: 0,
            width: 100_000,
            height: 100_000,
        };
        assert_eq!(tile.pixel_count(), 10_000_000_000);
    }
}
