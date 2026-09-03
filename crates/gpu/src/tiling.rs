//! 타일 분할 — 큰 이미지를 디바이스 한계 안에서 처리한다.
//!
//! 왜 필요한지는 실측이 답한다. 소프트웨어 렌더러의 `max_texture_dimension_2d`는
//! 8192인데 Sony α1의 센서 폭은 8704다. 최신 GPU는 통상 16384를 지원하지만,
//! `project.md` §3의 GPU 메모리 목표(60MP에서 <2GB)를 지키려면 실기에서도 전체를
//! 한 번에 올릴 수 없다.
//!
//! 이 모듈은 **출력 영역을 어떻게 나눌지**만 결정한다. 실제 실행은
//! [`crate::DevelopPipeline`]이 담당한다.

use crate::develop::Tile;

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
