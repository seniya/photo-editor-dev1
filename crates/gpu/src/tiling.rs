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
use photo_core::raw_frame::RawFrame;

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
