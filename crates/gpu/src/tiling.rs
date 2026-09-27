//! 타일 분할 — 큰 이미지를 디바이스 한계 안에서 처리한다.
//!
//! 왜 필요한지는 실측이 답한다. 소프트웨어 렌더러의 `max_texture_dimension_2d`는
//! 8192인데 Sony α1의 센서 폭은 8704다. 최신 GPU는 통상 16384를 지원하지만,
//! `project.md` §3의 GPU 메모리 목표(60MP에서 <2GB)를 지키려면 실기에서도 전체를
//! 한 번에 올릴 수 없다.
//!
//! 이 모듈은 **출력 영역을 어떻게 나눌지**만 결정한다. 실제 실행은
//! [`crate::DevelopPipeline`]이 담당한다.

use crate::context::{GpuContext, GpuError};
use crate::develop::{DevelopParams, DevelopPipeline, Tile};
use photo_core::raw_frame::{CfaPattern, RawFrame, RawMetadata};

/// 한 프레임을 어떻게 타일로 나눠 처리할지에 대한 계획.
///
/// 업로드와 렌더링을 분리하려면 "어떤 타일들을 처리할지"가 먼저 확정되어야 한다.
/// 계획을 값으로 분리해 두면 **같은 계획으로 파라미터만 바꿔 반복 렌더링**할 수 있고,
/// 그것이 슬라이더 조작의 실제 형태다.
///
/// 두 좌표계가 섞이기 쉬우므로 구분해 둔다. [`Self::tiles`]는 **출력 좌표계**의 배치
/// 위치이고, [`Self::render_tiles`]는 파이프라인에 넘길 **센서 좌표계**의 타일이다.
/// 축소 배율이 1이 아니면 두 값이 달라진다.
#[derive(Debug, Clone)]
pub struct TilePlan {
    scale: u32,
    out_width: u32,
    out_height: u32,
    max_tile: u32,
    /// 출력 좌표계의 타일 목록.
    tiles: Vec<Tile>,
    /// 각 타일이 대응하는 센서 좌표 원점.
    sensor_origins: Vec<(u32, u32)>,
}

impl TilePlan {
    /// 프레임과 파라미터로부터 계획을 세운다.
    pub fn build(
        ctx: &GpuContext,
        frame: &RawFrame,
        params: DevelopParams,
    ) -> Result<Self, GpuError> {
        let area = frame.metadata.active_area;
        let scale = params.scale.max(1);

        let out_width = (area.width / scale).max(1);
        let out_height = (area.height / scale).max(1);

        // 타일 크기는 **배율을 반영해야** 한다. 출력 타일이 덮는 센서 범위는 배율만큼
        // 넓어지므로, 배율을 무시하면 텍스처 한계를 넘는다.
        let device_max = DevelopPipeline::max_output_tile(ctx, scale);
        // 한계를 꽉 채우면 드라이버가 여유 메모리를 확보하지 못해 실패하는 경우가
        // 있어 절반으로 잡되, 너무 작으면 타일 수가 폭증하므로 하한을 둔다.
        let max_tile = (device_max / 2).max(256).min(device_max);
        // 왜곡 Jacobian과 홀수 축소의 반올림 여유를 남겨 원본 ROI가 장치 한계를 넘지 않게 한다.
        let max_tile = if params.lens.is_identity() {
            max_tile
        } else {
            max_tile.min(512).min((device_max / 4).max(1))
        };

        let tiles = split(
            Tile {
                x: 0,
                y: 0,
                width: out_width,
                height: out_height,
            },
            max_tile,
        );
        if tiles.is_empty() {
            return Err(GpuError::ExceedsLimits {
                what: "처리할 출력 영역".to_string(),
                requested: 0,
                limit: max_tile,
            });
        }

        let sensor_origins = tiles
            .iter()
            .map(|t| (area.left + t.x * scale, area.top + t.y * scale))
            .collect();

        Ok(Self {
            scale,
            out_width,
            out_height,
            max_tile,
            tiles,
            sensor_origins,
        })
    }

    /// 전체 이미지 좌표를 유지하며 가시 출력 영역만 최대 512px 타일로 준비한다.
    pub fn restrict_to_region(&mut self, frame: &RawFrame, region: Tile) {
        let x = region.x.min(self.out_width.saturating_sub(1));
        let y = region.y.min(self.out_height.saturating_sub(1));
        let width = region.width.max(1).min(self.out_width - x);
        let height = region.height.max(1).min(self.out_height - y);
        self.max_tile = self.max_tile.min(512);
        self.tiles = split(
            Tile {
                x,
                y,
                width,
                height,
            },
            self.max_tile,
        );
        let area = frame.metadata.active_area;
        self.sensor_origins = self
            .tiles
            .iter()
            .map(|t| (area.left + t.x * self.scale, area.top + t.y * self.scale))
            .collect();
    }

    /// 출력 폭 상한에 맞는 축소 배율을 고른다.
    ///
    /// 프리뷰는 화면에 보이는 만큼만 처리하면 된다. 배율을 정수로 제한하는 이유는
    /// CFA 위상이 어긋나지 않게 하기 위해서다 — 소수 배율로 건너뛰면 색이 깨진다.
    ///
    /// 유효 영역이 상한보다 작으면 1을 반환한다(축소하지 않는다).
    pub fn scale_for_max_width(frame: &RawFrame, max_width: u32) -> u32 {
        scale_for_active_width(frame.metadata.active_area.width, max_width)
    }

    /// 축소 배율.
    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// 출력 폭 (픽셀).
    pub fn out_width(&self) -> u32 {
        self.out_width
    }

    /// 출력 높이 (픽셀).
    pub fn out_height(&self) -> u32 {
        self.out_height
    }

    /// 타일 한 변의 출력 픽셀 상한.
    pub fn max_tile(&self) -> u32 {
        self.max_tile
    }

    /// 출력 좌표계의 타일 배치.
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    /// 각 타일이 대상 이미지에서 차지할 좌상단 좌표.
    ///
    /// [`crate::DevelopPipeline::compose_into`]에 그대로 넘길 수 있다.
    pub fn placements(&self) -> Vec<(u32, u32)> {
        self.tiles.iter().map(|t| (t.x, t.y)).collect()
    }

    /// 파이프라인에 넘길 타일 목록. `x`/`y`는 **센서 좌표**, 크기는 출력 픽셀 수다.
    ///
    /// 업로드와 상주 자원 생성이 **같은 목록**을 봐야 순서가 대응한다. 두 곳에서
    /// 따로 계산하면 어긋나도 컴파일러가 잡아 주지 않으므로 한곳에 모았다.
    pub fn render_tiles(&self) -> Vec<Tile> {
        self.tiles
            .iter()
            .zip(&self.sensor_origins)
            .map(|(tile, origin)| Tile {
                x: origin.0,
                y: origin.1,
                width: tile.width,
                height: tile.height,
            })
            .collect()
    }
}

/// 유효 영역 폭과 상한으로부터 축소 배율을 고른다.
///
/// [`TilePlan::scale_for_max_width`]의 산술을 떼어 둔 것이다. `RawFrame`을 만들지
/// 않고 규칙을 검증할 수 있어야 하기 때문이다.
fn scale_for_active_width(active_width: u32, max_width: u32) -> u32 {
    if max_width == 0 || active_width <= max_width {
        1
    } else {
        active_width.div_ceil(max_width)
    }
}

/// 프리뷰 갱신 예산 (ms). 완료 조건 E5의 기준이다.
pub const PREVIEW_BUDGET_MS: f32 = 16.0;

/// 데모자이킹 경로의 종류. 비용과 홀수 배율 민감도가 여기서 갈린다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemosaicKind {
    /// 데모자이킹을 하지 않는다 (Foveon, linear DNG). 이웃을 읽지 않는다.
    None,
    /// 베이어 방향성 경로. **CFA 자리마다 다른 코드를 탄다.**
    Bayer,
    /// X-Trans 거리 가중 경로. 모든 표본을 같은 방식으로 훑는다.
    XTrans,
}

/// 프레임의 출력 화소당 현상 비용.
///
/// 같은 화소 수라도 프레임에 따라 비용이 **6배**까지 다르다. 단일 상수로 예산을
/// 잡으면 싼 프레임이 비싼 프레임 때문에 필요 이상 작게 그려진다. 그래서 두 축으로
/// 나눈다 — 데모자이킹 종류와 블랙 레벨의 위치 의존성이다.
///
/// 비율은 GTX 1070 / Vulkan에서 코퍼스 12개를 재어 얻었고, 각 조합의 **가장 비싼**
/// 파일을 기준으로 삼아 예측이 낙관적이지 않게 했다. 근거 표는
/// [phase0-benchmark §5.4](../../../docs/validation/phase0-benchmark.md)에 있다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderCost {
    kind: DemosaicKind,
    /// 블랙 레벨을 위치마다 조회해야 하는가.
    positional_black: bool,
}

/// 데모자이킹 종류별 기준 비용 (ms/MP).
///
/// - 데모자이킹 없음 0.20 — 이웃을 읽지 않으므로 압도적으로 싸다
/// - X-Trans 2.60 — 전용 6x6 경로의 비용이다. 배율 1~6에서 2.05~2.53으로 평탄하다
/// - 베이어 1.21 — **짝수 배율 기준이다.** 홀수 배율은 약 3배이며 그것은 배율
///   선택으로 피한다([`RenderCost::avoids_odd_scales`])
const MS_PER_MP_SEPARATED: f32 = 0.20;
const MS_PER_MP_XTRANS: f32 = 2.60;
const MS_PER_MP_BAYER: f32 = 1.21;

/// 위치별 블랙 레벨 조회의 비용 배수.
///
/// 베이어에서 실측했다 — 스칼라 1.21ms/MP(Canon 5D Mark IV)와 위치별 2.00ms/MP
/// (DJI FC6310)의 비다. 데모자이킹이 출력 화소마다 이웃을 스무 번 넘게 읽고 그
/// 표본마다 나머지 연산 두 번과 스토리지 읽기 한 번을 더하기 때문이다.
///
/// 로드맵120부터 DJI FC6310처럼 CFA 색마다 값이 하나인 패턴은 채널별 보정으로 접혀
/// (`develop::cfa_black_fold`) 이 배수를 치르지 않는다. 배수는 색으로 접히지 않는
/// 패턴(두 녹색이 다르거나 주기가 CFA와 어긋나는 경우)에만 남는다.
///
/// **X-Trans에 대해서는 추정이다.** 코퍼스에 위치별 블랙 레벨을 가진 X-Trans 파일이
/// 없다. X-Trans도 표본마다 같은 조회를 하므로 비슷하거나 더 클 것으로 본다.
const POSITIONAL_BLACK_PENALTY: f32 = 1.65;

impl RenderCost {
    /// 프레임 메타데이터에서 비용을 판정한다.
    ///
    /// 블랙 레벨은 패턴이 **있는지**가 아니라 위치별 조회가 실제로 필요한지를 본다.
    /// 값이 모두 같은 패턴은 스칼라로 접히므로(`black_pattern_cells`) 비용도 같다.
    /// `pattern.is_some()`으로 판정하면 Leica SL2와 Fujifilm X-T50이 치르지 않는
    /// 비용을 치르는 것으로 계산되어 프리뷰가 절반 크기로 줄어든다.
    pub fn of(metadata: &RawMetadata) -> Self {
        let kind = match &metadata.cfa {
            CfaPattern::Bayer(_) => DemosaicKind::Bayer,
            CfaPattern::XTrans(_) => DemosaicKind::XTrans,
            _ => DemosaicKind::None,
        };
        Self {
            kind,
            // CFA 색별로 접히는 패턴(DJI FC6310)도 위치 조회를 치르지 않는다.
            positional_black: metadata.black_level.uniform_base().is_none()
                && crate::develop::cfa_black_fold(metadata).is_none(),
        }
    }

    /// 데모자이킹 경로의 종류.
    pub fn kind(self) -> DemosaicKind {
        self.kind
    }

    /// 출력 100만 화소당 예상 소요 시간 (ms).
    pub fn ms_per_megapixel(self) -> f32 {
        let base = match self.kind {
            DemosaicKind::None => MS_PER_MP_SEPARATED,
            DemosaicKind::Bayer => MS_PER_MP_BAYER,
            DemosaicKind::XTrans => MS_PER_MP_XTRANS,
        };
        if self.positional_black {
            base * POSITIONAL_BLACK_PENALTY
        } else {
            base
        }
    }

    /// 홀수 배율을 피해야 하는가.
    ///
    /// 홀수 배율의 대가는 **CFA 자리별 분기가 워프 안에서 갈라지는** 데서 온다.
    /// 출력 화소 n이 센서 화소 `n × 배율`을 읽으므로, 배율이 짝수면 워크그룹의 모든
    /// 화소가 같은 CFA 자리에 떨어져 분기가 하나로 모인다.
    ///
    /// 그래서 **베이어 경로에만 해당한다.** X-Trans는 25개 표본을 같은 방식으로
    /// 훑어 분기가 없고, 실측에서도 배율 1~6이 2.05~2.53ms/MP로 평탄했다. 데모자이킹을
    /// 하지 않는 프레임도 마찬가지다. 이 경우에 홀수를 피하면 쓸 수 있는 배율의 절반을
    /// 이유 없이 버린다.
    pub fn avoids_odd_scales(self) -> bool {
        self.kind == DemosaicKind::Bayer
    }

    /// 주어진 시간 예산 안에 그릴 수 있는 출력 화소 수.
    pub fn pixel_budget(self, budget_ms: f32) -> u32 {
        let pixels = (budget_ms / self.ms_per_megapixel()) * 1_000_000.0;
        pixels.clamp(1.0, u32::MAX as f32) as u32
    }
}

/// 화면 표시용 축소 배율을 고른다.
///
/// [`scale_for_active_width`]와 목적이 다르다. 그쪽은 "출력이 이 폭을 넘지 않게"가
/// 계약이고, 이쪽은 "이 폭의 화면을 채우는 가장 좋은 그림을 예산 안에 그린다"다.
/// 두 가지가 다르다.
///
/// # 홀수 배율을 피한다
///
/// 홀수 배율은 짝수 배율보다 화소당 **약 3배** 비싸다. 출력 화소 n이 센서 화소
/// `n × 배율`을 읽으므로, 배율이 짝수면 워크그룹의 모든 화소가 같은 CFA 자리에
/// 떨어져 워프 전체가 같은 분기를 탄다. 홀수면 패리티가 번갈아 바뀌어 데모자이킹
/// 분기가 워프 안에서 갈라지고 GPU가 양쪽을 모두 실행한다.
///
/// 실측에서 배율 2는 12.52MP를 12.3ms에, 배율 3은 그보다 작은 5.57MP를 15.7ms에
/// 그렸다 — **큰 쪽이 더 빠르다**([phase0-benchmark
/// §5.1](../../../docs/validation/phase0-benchmark.md)).
///
/// # 목표보다 크게 그려도 된다
///
/// 화면에 올릴 때 블릿이 뷰포트로 크기를 맞추므로, 목표보다 크게 그린 뒤 줄이는
/// 것이 가능하다. 그래서 목표를 **덮는** 가장 싼 짝수 배율을 먼저 고른다. 목표보다
/// 작게 그려 늘리는 것과 달리 세부를 잃지 않는다.
///
/// # 예산을 넘으면 작게 그린다
///
/// 덮는 배율이 [`DISPLAY_PIXEL_BUDGET`]을 넘으면 예산에 들어올 때까지 배율을
/// 키운다(= 출력을 줄인다). 이때는 목표보다 작은 그림을 늘려 보여주게 되므로
/// 부드러워지지만, 예산을 넘겨 슬라이더가 끊기는 것보다 낫다.
///
/// 유효 영역이 목표보다 작으면 1을 반환한다. 배율 1도 갈라짐을 피할 수 없지만
/// 1:1로 보는 방법이 달리 없다.
pub fn scale_for_display(
    active_width: u32,
    active_height: u32,
    target_width: u32,
    cost: RenderCost,
    budget_ms: f32,
) -> u32 {
    if target_width == 0 || active_width <= target_width {
        return 1;
    }

    let pixel_budget = u64::from(cost.pixel_budget(budget_ms));
    // 데모자이킹이 없는 프레임은 홀수 배율의 대가가 없으므로 1씩 움직인다.
    let step = if cost.avoids_odd_scales() { 2 } else { 1 };

    // 목표를 덮는 가장 큰(=출력이 가장 작은) 배율.
    let mut scale = active_width / target_width;
    if cost.avoids_odd_scales() {
        scale &= !1;
    }
    if scale == 0 {
        // 목표를 덮을 수 있는 배율이 없다. 가장 큰 그림을 주는 배율이 최선이며,
        // 목표보다 작게 나오는 것은 정상이다.
        scale = step;
    }

    while output_pixels(active_width, active_height, scale) > pixel_budget {
        scale += step;
        // 배율이 유효 영역보다 커지면 출력이 1픽셀이 되어 더 줄일 것이 없다.
        if scale >= active_width {
            break;
        }
    }
    scale
}

/// 주어진 배율에서의 출력 화소 수.
///
/// u64로 계산한다. 1억 화소급에서 u32 곱셈이 넘칠 수 있다.
fn output_pixels(active_width: u32, active_height: u32, scale: u32) -> u64 {
    let scale = scale.max(1);
    u64::from(active_width / scale) * u64::from(active_height / scale)
}

/// 출력 영역을 타일로 나눈다.
///
/// 반환 순서는 위에서 아래, 왼쪽에서 오른쪽이다. 순서를 고정하는 이유는 결과를
/// 조립할 때 예측 가능해야 하고, 프리뷰에서 화면 위쪽부터 채워지는 편이 체감
/// 반응성에 유리하기 때문이다.
///
/// `max_tile`이 0이면 빈 벡터를 반환한다 — 나눌 수 없는 요청에 대해 무한 루프를
/// 돌거나 패닉하는 것보다 명시적으로 아무것도 하지 않는 편이 낫다.
pub fn split(area: Tile, max_tile: u32) -> Vec<Tile> {
    if max_tile == 0 || area.width == 0 || area.height == 0 {
        return Vec::new();
    }

    let cols = area.width.div_ceil(max_tile);
    let rows = area.height.div_ceil(max_tile);
    let mut tiles = Vec::with_capacity((cols as usize) * (rows as usize));

    for row in 0..rows {
        let y = area.y + row * max_tile;
        // 마지막 행은 남은 만큼만 처리한다. 균등 분할을 고집하면 경계를 넘어간다.
        let height = (area.height - row * max_tile).min(max_tile);

        for col in 0..cols {
            let x = area.x + col * max_tile;
            let width = (area.width - col * max_tile).min(max_tile);
            tiles.push(Tile {
                x,
                y,
                width,
                height,
            });
        }
    }
    tiles
}

/// 타일 픽셀을 전체 이미지 버퍼의 지정 위치에 복사한다.
///
/// `dest`는 `dest_width * dest_height * 4` 크기의 RGBA8 버퍼이고, `tile_pixels`는
/// `tile_width * tile_height` 크기의 RGBA8 픽셀이다. `(dest_x, dest_y)`는 **출력
/// 좌표계**의 붙여넣을 위치다.
///
/// 센서 좌표가 아니라 출력 좌표를 받는 이유는, 축소 배율이 1이 아니면 두 좌표계가
/// 달라지기 때문이다. 호출 측이 이미 알고 있는 값을 그대로 넘기게 하는 편이
/// 여기서 다시 환산하는 것보다 오해가 적다.
///
/// 범위를 벗어나는 부분은 조용히 건너뛴다. 정상 경로에서는 발생하지 않지만,
/// 어긋났을 때 패닉하는 대신 부분 결과를 남기는 편이 진단에 낫다.
#[allow(clippy::too_many_arguments)]
pub fn blit(
    dest: &mut [u8],
    dest_width: u32,
    dest_height: u32,
    dest_x: u32,
    dest_y: u32,
    tile_width: u32,
    tile_height: u32,
    tile_pixels: &[u8],
) {
    let rel_x = dest_x;
    let rel_y = dest_y;
    let tile = Tile {
        x: 0,
        y: 0,
        width: tile_width,
        height: tile_height,
    };

    for row in 0..tile.height {
        let dy = rel_y + row;
        if dy >= dest_height {
            break;
        }

        let src_start = (row as usize) * (tile.width as usize) * 4;
        let src_end = src_start + (tile.width as usize) * 4;
        if src_end > tile_pixels.len() {
            break;
        }

        // 대상 폭을 넘어가는 부분은 잘라낸다.
        let copy_width = tile.width.min(dest_width.saturating_sub(rel_x));
        if copy_width == 0 {
            continue;
        }
        let dst_start = ((dy as usize) * (dest_width as usize) + rel_x as usize) * 4;
        let dst_end = dst_start + (copy_width as usize) * 4;
        if dst_end > dest.len() {
            break;
        }

        dest[dst_start..dst_end]
            .copy_from_slice(&tile_pixels[src_start..src_start + (copy_width as usize) * 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 테스트용 비용. 필드가 비공개이므로 여기서 만든다.
    fn cost(kind: DemosaicKind, positional_black: bool) -> RenderCost {
        RenderCost {
            kind,
            positional_black,
        }
    }

    /// 비용 순서가 실측을 따라야 한다.
    ///
    /// 값 자체는 측정에서 왔으므로 갱신될 수 있다. 하지만 순서가 뒤집히면 판정
    /// 논리가 무의미해지므로 그것을 고정한다.
    #[test]
    fn cost_ordering_follows_measurement() {
        let sep = cost(DemosaicKind::None, false).ms_per_megapixel();
        let bayer = cost(DemosaicKind::Bayer, false).ms_per_megapixel();
        let xtrans = cost(DemosaicKind::XTrans, false).ms_per_megapixel();
        let patterned = cost(DemosaicKind::Bayer, true).ms_per_megapixel();

        assert!(sep < bayer, "데모자이킹 없는 쪽이 싸야 한다");
        assert!(bayer < xtrans, "X-Trans가 25개 표본을 훑어 조금 더 비싸다");
        assert!(bayer < patterned, "위치별 블랙 레벨이 더 비싸야 한다");
        // 실측에서 6배 이상 차이가 났다. 등급을 나눈 이유가 이 폭이다.
        assert!(bayer / sep > 5.0);
    }

    /// 위치별 블랙 레벨 배수가 실측값(DJI 2.00ms/MP)을 재현해야 한다.
    #[test]
    fn positional_black_penalty_reproduces_measurement() {
        let dji = cost(DemosaicKind::Bayer, true).ms_per_megapixel();
        assert!(
            (dji - 2.00).abs() < 0.01,
            "DJI FC6310 실측 2.00ms/MP와 어긋난다: {dji}"
        );
    }

    /// 홀수 배율을 피하는 것은 베이어 경로뿐이어야 한다.
    ///
    /// X-Trans는 표본을 같은 방식으로 훑어 분기가 없고, 실측에서 배율 1~6이
    /// 2.05~2.53ms/MP로 평탄했다. 여기서 X-Trans까지 홀수를 피하면 쓸 수 있는
    /// 배율의 절반을 이유 없이 버린다.
    #[test]
    fn only_bayer_avoids_odd_scales() {
        assert!(cost(DemosaicKind::Bayer, false).avoids_odd_scales());
        assert!(cost(DemosaicKind::Bayer, true).avoids_odd_scales());
        assert!(!cost(DemosaicKind::XTrans, false).avoids_odd_scales());
        assert!(!cost(DemosaicKind::None, false).avoids_odd_scales());
    }

    /// 예산이 클수록 그릴 수 있는 화소가 많아야 한다.
    #[test]
    fn pixel_budget_grows_with_time_budget() {
        let c = cost(DemosaicKind::Bayer, false);
        assert!(c.pixel_budget(32.0) > c.pixel_budget(16.0));
        // 16ms / 1.21ms/MP = 13.2MP.
        let mp = c.pixel_budget(PREVIEW_BUDGET_MS) as f64 / 1e6;
        assert!((mp - 13.2).abs() < 0.2, "{mp}MP");
    }

    /// 예산이 0이나 음수여도 패닉하거나 되돌아가지 않아야 한다.
    #[test]
    fn pixel_budget_handles_degenerate_input() {
        let c = cost(DemosaicKind::Bayer, false);
        assert_eq!(c.pixel_budget(0.0), 1);
        assert_eq!(c.pixel_budget(-5.0), 1);
    }

    /// 데모자이킹이 없는 프레임에는 홀수 배율을 허용해야 한다.
    #[test]
    fn separated_frames_may_use_odd_scales() {
        // 4032x3024 linear DNG, 목표 1300px. 3으로 나누면 1344px로 목표를 덮는다.
        let scale = scale_for_display(
            4032,
            3024,
            1300,
            cost(DemosaicKind::None, false),
            PREVIEW_BUDGET_MS,
        );
        assert_eq!(
            scale, 3,
            "짝수만 고르면 배율 2(2016px)로 필요 이상 크게 그린다"
        );
    }

    /// X-Trans도 홀수 배율을 쓸 수 있어야 한다.
    #[test]
    fn xtrans_frames_may_use_odd_scales() {
        // Fujifilm X-T50 7752px, 목표 2500px. 배율 3이 2584px로 목표를 덮는다.
        let scale = scale_for_display(
            7752,
            5178,
            2500,
            cost(DemosaicKind::XTrans, false),
            PREVIEW_BUDGET_MS,
        );
        assert_eq!(scale, 3);
    }

    /// 위치별 블랙 레벨 프레임은 같은 조건에서 더 작게 그려야 한다.
    #[test]
    fn positional_black_level_gets_a_smaller_budget() {
        // 8392x5613(47.1MP), 4K 목표. 배율 2는 11.8MP다.
        let uniform = scale_for_display(
            8392,
            5613,
            3840,
            cost(DemosaicKind::Bayer, false),
            PREVIEW_BUDGET_MS,
        );
        let positional = scale_for_display(
            8392,
            5613,
            3840,
            cost(DemosaicKind::Bayer, true),
            PREVIEW_BUDGET_MS,
        );
        assert_eq!(uniform, 2, "균일 블랙 레벨이면 배율 2가 예산 안이다");
        assert!(
            positional > uniform,
            "위치별이면 더 작게 그려야 한다: {positional} vs {uniform}"
        );
    }

    /// 표시 배율은 홀수를 고르지 않아야 한다.
    ///
    /// 이것이 이 함수가 존재하는 이유다. 홀수 배율은 화소당 약 3배 비싸다.
    #[test]
    fn display_scale_is_never_odd_above_one() {
        // 폭·목표를 넓게 훑어 홀수가 하나도 나오지 않는지 본다.
        for width in [4000u32, 5220, 6744, 8272, 8660, 11656] {
            let height = width * 2 / 3;
            for target in [800u32, 1280, 1600, 1920, 2560, 2900, 3840] {
                for c in [
                    cost(DemosaicKind::Bayer, false),
                    cost(DemosaicKind::Bayer, true),
                ] {
                    let scale = scale_for_display(width, height, target, c, PREVIEW_BUDGET_MS);
                    assert!(
                        scale == 1 || scale.is_multiple_of(2),
                        "{width}px 센서 / 목표 {target}px / {c:?}에서 홀수 배율 {scale}"
                    );
                }
                let scale = scale_for_display(
                    width,
                    height,
                    target,
                    cost(DemosaicKind::Bayer, false),
                    PREVIEW_BUDGET_MS,
                );
                assert!(
                    scale == 1 || scale.is_multiple_of(2),
                    "{width}px 센서 / 목표 {target}px에서 홀수 배율 {scale}이 선택됐다"
                );
            }
        }
    }

    /// 목표를 덮는 배율을 고를 수 있으면 덮어야 한다.
    ///
    /// 블릿이 줄여 주므로 크게 그리는 것이 손해가 아니다. 작게 그려 늘리면 세부를
    /// 잃고 되돌릴 수 없다.
    #[test]
    fn display_scale_covers_the_target_when_budget_allows() {
        // Sony ILCE-1 50.1MP, 4K 창.
        let scale = scale_for_display(
            8660,
            5784,
            2900,
            cost(DemosaicKind::Bayer, false),
            PREVIEW_BUDGET_MS,
        );
        assert_eq!(scale, 2, "배율 2(4330px, 12.5MP)가 예산 안에 든다");
        assert!(8660 / scale >= 2900, "출력이 목표를 덮어야 한다");
    }

    /// 예산을 넘으면 목표보다 작게라도 그려야 한다.
    #[test]
    fn display_scale_backs_off_when_over_budget() {
        // 1.5억 화소 가상 센서. 배율 2로는 37MP가 되어 예산을 크게 넘는다.
        let (w, h) = (15_000u32, 10_000u32);
        let c = cost(DemosaicKind::Bayer, false);
        let scale = scale_for_display(w, h, 3840, c, PREVIEW_BUDGET_MS);
        let pixels = output_pixels(w, h, scale);
        assert!(
            pixels <= u64::from(c.pixel_budget(PREVIEW_BUDGET_MS)),
            "배율 {scale}의 출력 {pixels}화소가 예산을 넘는다"
        );
        assert!(scale.is_multiple_of(2), "물러날 때도 짝수여야 한다");
    }

    /// 유효 영역이 목표보다 작으면 확대하지 않는다.
    #[test]
    fn display_scale_is_one_when_sensor_is_smaller_than_target() {
        let c = cost(DemosaicKind::Bayer, false);
        assert_eq!(scale_for_display(1600, 1200, 3840, c, PREVIEW_BUDGET_MS), 1);
        // 딱 같을 때도 축소하지 않는다.
        assert_eq!(scale_for_display(3840, 2160, 3840, c, PREVIEW_BUDGET_MS), 1);
    }

    /// 목표가 유효 영역의 절반보다 크면 짝수로는 덮을 수 없다.
    ///
    /// 이때 배율 2가 최선이다 — 목표보다 작지만 홀수 배율 1은 더 비싸고, 그보다
    /// 큰 짝수는 더 작아진다.
    #[test]
    fn display_scale_falls_back_to_two_when_no_even_scale_covers() {
        // 5000px 센서에 목표 3000px. 배율 1은 덮지만 홀수고, 배율 2는 2500px다.
        let scale = scale_for_display(
            5000,
            3333,
            3000,
            cost(DemosaicKind::Bayer, false),
            PREVIEW_BUDGET_MS,
        );
        assert_eq!(scale, 2);
        assert!(
            5000 / scale < 3000,
            "이 경우는 목표를 덮지 못하는 것이 정상이다"
        );
    }

    /// 목표가 0이어도 패닉하지 않아야 한다.
    #[test]
    fn display_scale_handles_zero_target() {
        assert_eq!(
            scale_for_display(
                8660,
                5784,
                0,
                cost(DemosaicKind::Bayer, false),
                PREVIEW_BUDGET_MS
            ),
            1
        );
    }

    /// 예산이 0이면 무한 루프에 빠지지 않아야 한다.
    #[test]
    fn display_scale_terminates_with_zero_budget() {
        let scale = scale_for_display(8660, 5784, 1600, cost(DemosaicKind::Bayer, false), 0.0);
        assert!(scale >= 2, "배율 {scale}");
    }

    /// 출력 화소 수 계산이 1억 화소급에서 넘치지 않아야 한다.
    #[test]
    fn output_pixels_does_not_overflow() {
        // 15000x10000 = 1.5억 화소. u32 곱셈이면 넘친다.
        assert_eq!(output_pixels(15_000, 10_000, 1), 150_000_000);
        assert_eq!(output_pixels(15_000, 10_000, 2), 7_500u64 * 5_000);
    }

    /// 딱 나누어지는 영역은 균등한 타일로 쪼개져야 한다.
    #[test]
    fn evenly_divisible_area_splits_uniformly() {
        let area = Tile {
            x: 0,
            y: 0,
            width: 64,
            height: 32,
        };
        let tiles = split(area, 32);
        assert_eq!(tiles.len(), 2);
        assert_eq!(
            tiles[0],
            Tile {
                x: 0,
                y: 0,
                width: 32,
                height: 32
            }
        );
        assert_eq!(
            tiles[1],
            Tile {
                x: 32,
                y: 0,
                width: 32,
                height: 32
            }
        );
    }

    /// 나머지가 있는 영역은 마지막 타일이 작아야 한다.
    ///
    /// 균등 분할을 고집하면 경계를 넘어 읽거나 픽셀을 빠뜨린다.
    #[test]
    fn remainder_produces_smaller_last_tile() {
        let area = Tile {
            x: 0,
            y: 0,
            width: 70,
            height: 50,
        };
        let tiles = split(area, 32);
        // 폭 70 → 32/32/6, 높이 50 → 32/18. 총 6개.
        assert_eq!(tiles.len(), 6);

        // 모든 타일을 합치면 원래 면적과 같아야 한다.
        let covered: u64 = tiles.iter().map(|t| t.pixel_count()).sum();
        assert_eq!(covered, 70 * 50);

        // 어떤 타일도 영역을 넘지 않아야 한다.
        for t in &tiles {
            assert!(t.x + t.width <= area.x + area.width, "폭 초과: {t:?}");
            assert!(t.y + t.height <= area.y + area.height, "높이 초과: {t:?}");
        }
    }

    /// 오프셋이 있는 영역도 올바르게 나뉘어야 한다.
    #[test]
    fn offset_area_keeps_origin() {
        let area = Tile {
            x: 100,
            y: 200,
            width: 40,
            height: 40,
        };
        let tiles = split(area, 32);
        assert_eq!(tiles.len(), 4);
        assert_eq!(tiles[0].x, 100);
        assert_eq!(tiles[0].y, 200);
        assert_eq!(tiles[3].x, 132);
        assert_eq!(tiles[3].y, 232);
    }

    /// 나눌 수 없는 요청은 빈 결과여야 한다.
    #[test]
    fn degenerate_requests_return_empty() {
        let area = Tile {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        assert!(split(area, 0).is_empty());
        assert!(
            split(
                Tile {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 10
                },
                32
            )
            .is_empty()
        );
    }

    /// 타일을 조립하면 원래 이미지가 복원되어야 한다.
    #[test]
    fn blit_reassembles_tiles() {
        let w = 6u32;
        let h = 4u32;
        // 각 픽셀을 좌표로 식별할 수 있는 값으로 채운다.
        let source: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 256) as u8, 0, 0, 255])
            .collect();

        let area = Tile {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        let mut dest = vec![0u8; (w * h * 4) as usize];

        for tile in split(area, 4) {
            // 타일 픽셀을 원본에서 잘라낸다.
            let mut tile_pixels = Vec::new();
            for row in 0..tile.height {
                let y = tile.y + row;
                let start = ((y * w + tile.x) * 4) as usize;
                let end = start + (tile.width * 4) as usize;
                tile_pixels.extend_from_slice(&source[start..end]);
            }
            blit(
                &mut dest,
                w,
                h,
                tile.x,
                tile.y,
                tile.width,
                tile.height,
                &tile_pixels,
            );
        }

        assert_eq!(dest, source, "조립 결과가 원본과 달라졌다");
    }

    /// 대상 범위를 벗어나는 타일은 패닉 없이 잘려야 한다.
    #[test]
    fn blit_clips_out_of_range_tiles() {
        let mut dest = vec![0u8; 4 * 4 * 4];
        let tile = Tile {
            x: 2,
            y: 2,
            width: 4,
            height: 4,
        };
        let pixels = vec![0xFFu8; (4 * 4 * 4) as usize];

        // 4x4 대상에 (2,2)부터 4x4를 쓰면 절반이 넘어간다. 패닉하지 않아야 한다.
        blit(
            &mut dest,
            4,
            4,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            &pixels,
        );

        // 왼쪽 위는 건드리지 않았고, 겹치는 영역은 채워졌다.
        assert_eq!(dest[0], 0);
        let inside = ((2 * 4 + 2) * 4) as usize;
        assert_eq!(dest[inside], 0xFF);
    }
}

#[cfg(test)]
mod plan_tests {
    use super::scale_for_active_width;

    /// 유효 영역이 상한보다 작거나 같으면 축소하지 않는다.
    #[test]
    fn small_sensor_is_not_scaled() {
        assert_eq!(scale_for_active_width(1200, 1600), 1);
        assert_eq!(scale_for_active_width(1600, 1600), 1);
    }

    /// 상한을 넘으면 **넘지 않는 최소 정수 배율**을 고른다.
    ///
    /// 내림하면 출력이 상한을 초과해 창보다 큰 프리뷰를 만들게 된다. Sony α1의
    /// 8660px가 실제로 이 경계에 걸린다 — 5로 나누면 1732px로 1600을 넘는다.
    #[test]
    fn oversized_sensor_picks_ceiling_scale() {
        let scale = scale_for_active_width(8660, 1600);
        assert_eq!(scale, 6);
        assert!(8660 / scale <= 1600, "고른 배율이 상한을 지켜야 한다");
        assert_eq!(scale_for_active_width(3200, 1600), 2);
        assert_eq!(scale_for_active_width(3201, 1600), 3);
    }

    /// 상한 0은 축소하지 않는 것으로 본다. 0으로 나누지 않는다.
    #[test]
    fn zero_limit_does_not_divide_by_zero() {
        assert_eq!(scale_for_active_width(8660, 0), 1);
    }
}
