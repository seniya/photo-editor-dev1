//! 이미지 방향 — 촬영 시 카메라가 기록한 회전·반전을 적용한다.
//!
//! ## 왜 별도 개념인가
//!
//! 센서는 항상 같은 방향으로 데이터를 읽는다. 카메라를 세로로 들고 찍으면 센서 데이터는
//! 옆으로 누운 상태로 기록되고, **어느 방향이 위쪽인지는 EXIF 태그로만 알 수 있다.**
//!
//! 이것을 적용하지 않으면 세로로 촬영한 사진이 전부 90도 누워 나온다. 오류가 나지 않고
//! 조용히 틀리는 종류이며, 사용자는 방향이 당연히 적용되어 있다고 기대한다.
//!
//! ## 왜 파이프라인이 아니라 표시 단계에서 적용하는가
//!
//! 현상 파이프라인은 **센서 좌표계**에서 동작한다 — 데모자이킹은 CFA 격자의 위상에
//! 의존하고, 타일 분할도 센서 좌표로 계산한다. 방향을 파이프라인 안에서 적용하면 그
//! 전제가 흔들리고, 90도 회전에서는 출력 폭과 높이가 뒤바뀌어 타일 계획까지 영향을
//! 받는다.
//!
//! 방향은 **"어느 쪽이 위쪽인가"라는 표시상의 문제**이므로 결과 픽셀에 적용하는 것이
//! 자연스럽다. 장차 회전·크롭 같은 편집 연산도 같은 자리에 놓인다.

/// 이미지 방향 변환.
///
/// EXIF의 여덟 가지 방향을 세 개의 불로 표현한다. 열거형으로 여덟 경우를 나열하는 대신
/// 이렇게 두는 이유는 **변환의 합성과 역변환이 자연스럽고**, 좌표 계산이 분기 없이
/// 끝나기 때문이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orientation {
    /// x축과 y축을 교환한다. 90도 회전 계열에서 참이다.
    pub swap_xy: bool,
    /// 열 순서를 뒤집는다 (좌우 반전).
    pub flip_x: bool,
    /// 행 순서를 뒤집는다 (상하 반전).
    pub flip_y: bool,
}

impl Orientation {
    /// 변환하지 않는 방향.
    pub const NORMAL: Self = Self {
        swap_xy: false,
        flip_x: false,
        flip_y: false,
    };

    /// LibRaw의 `sizes.flip` 비트필드로부터 만든다.
    ///
    /// dcraw와 같은 규약이다.
    ///
    /// - 비트 2 (값 4): 행과 열 교환
    /// - 비트 1 (값 2): 행 순서 뒤집기
    /// - 비트 0 (값 1): 열 순서 뒤집기
    ///
    /// 따라서 0은 회전 없음, 3은 180도, 5는 90도 반시계, 6은 90도 시계 방향이다.
    /// 범위를 벗어난 값은 회전 없음으로 본다 — 방향을 모를 때 원본 그대로 두는 것이
    /// 임의로 회전시키는 것보다 안전하다.
    pub fn from_libraw_flip(flip: u32) -> Self {
        if flip > 7 {
            return Self::NORMAL;
        }
        Self {
            swap_xy: flip & 4 != 0,
            flip_y: flip & 2 != 0,
            flip_x: flip & 1 != 0,
        }
    }

    /// LibRaw `flip` 값(0~7)으로 되돌린다. [`from_libraw_flip`](Self::from_libraw_flip)의 역이다.
    pub fn to_libraw_flip(self) -> u32 {
        u32::from(self.swap_xy) * 4 + u32::from(self.flip_y) * 2 + u32::from(self.flip_x)
    }

    /// 여덟 방향 전체.
    pub fn all() -> [Self; 8] {
        std::array::from_fn(|i| Self::from_libraw_flip(i as u32))
    }

    /// 원본 정규 좌표(0~1)를 이 방향을 적용한 출력 정규 좌표로 보낸다.
    /// [`source_coords`](Self::source_coords)의 정규 좌표 역방향이다(뒤집기 → 교환).
    pub fn forward(&self, p: [f32; 2]) -> [f32; 2] {
        let mut p = p;
        if self.flip_x {
            p[0] = 1.0 - p[0];
        }
        if self.flip_y {
            p[1] = 1.0 - p[1];
        }
        if self.swap_xy {
            p.swap(0, 1);
        }
        p
    }

    /// 출력 정규 좌표를 원본 정규 좌표로 되돌린다(교환 → 뒤집기).
    pub fn inverse(&self, p: [f32; 2]) -> [f32; 2] {
        let mut p = p;
        if self.swap_xy {
            p.swap(0, 1);
        }
        if self.flip_x {
            p[0] = 1.0 - p[0];
        }
        if self.flip_y {
            p[1] = 1.0 - p[1];
        }
        p
    }

    /// 이 방향을 적용한 뒤 `next`를 적용한 합성 방향.
    pub fn then(self, next: Self) -> Self {
        // 여덟 원소 중 한 점의 상이 같은 것은 하나뿐이다(대칭축 밖의 표본점, 이진수로 정확한 값).
        let probe = [0.25, 0.625];
        let want = next.forward(self.forward(probe));
        Self::all()
            .into_iter()
            .find(|o| o.forward(probe) == want)
            .expect("정이면체 군은 합성에 닫혀 있다")
    }

    /// 거울상(좌우가 바뀌는 변환)인가. 교환·뒤집기 개수가 홀수면 거울상이다.
    pub fn is_reflection(&self) -> bool {
        (u8::from(self.swap_xy) + u8::from(self.flip_x) + u8::from(self.flip_y)) % 2 == 1
    }

    /// 시계 방향 90°.
    pub const ROTATE_CW: Self = Self {
        swap_xy: true,
        flip_x: false,
        flip_y: true,
    };
    /// 반시계 방향 90°.
    pub const ROTATE_CCW: Self = Self {
        swap_xy: true,
        flip_x: true,
        flip_y: false,
    };
    /// 좌우 뒤집기.
    pub const FLIP_HORIZONTAL: Self = Self {
        swap_xy: false,
        flip_x: true,
        flip_y: false,
    };
    /// 상하 뒤집기.
    pub const FLIP_VERTICAL: Self = Self {
        swap_xy: false,
        flip_x: false,
        flip_y: true,
    };

    /// 변환이 필요한지 여부. 거짓이면 호출 측이 복사를 건너뛸 수 있다.
    pub fn is_identity(&self) -> bool {
        !self.swap_xy && !self.flip_x && !self.flip_y
    }

    /// 변환 후의 크기를 반환한다.
    ///
    /// 90도 계열에서는 폭과 높이가 뒤바뀐다. 창 크기와 출력 버퍼 크기 계산에 쓴다.
    pub fn output_size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.swap_xy {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// 변환 후 좌표 `(x, y)`에 해당하는 **원본 좌표**를 반환한다.
    ///
    /// 출력 픽셀을 순회하며 원본에서 값을 끌어오는 형태(gather)로 쓴다. 원본을 순회하며
    /// 흩뿌리는 형태(scatter)보다 나은 이유는 출력의 모든 픽셀이 정확히 한 번씩 채워짐이
    /// 보장되기 때문이다 — scatter는 반올림이나 계산 오류가 빈 픽셀로 나타난다.
    ///
    /// `src_width`/`src_height`는 **원본** 크기다.
    pub fn source_coords(&self, x: u32, y: u32, src_width: u32, src_height: u32) -> (u32, u32) {
        // 먼저 교환을 되돌린다. 출력 좌표계에서 원본 좌표계로 가는 방향이므로
        // 적용 순서가 반대다.
        let (mut sx, mut sy) = if self.swap_xy { (y, x) } else { (x, y) };
        if self.flip_x {
            sx = src_width.saturating_sub(1).saturating_sub(sx);
        }
        if self.flip_y {
            sy = src_height.saturating_sub(1).saturating_sub(sy);
        }
        (sx, sy)
    }

    /// RGBA8 이미지에 방향을 적용해 새 버퍼를 만든다.
    ///
    /// 변환이 항등이면 입력을 그대로 돌려준다 — 불필요한 복사를 피한다.
    /// 반환값은 `(픽셀, 폭, 높이)`다.
    pub fn apply_rgba8(&self, pixels: Vec<u8>, width: u32, height: u32) -> (Vec<u8>, u32, u32) {
        if self.is_identity() {
            return (pixels, width, height);
        }

        let (out_w, out_h) = self.output_size(width, height);
        let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
        for y in 0..out_h {
            for x in 0..out_w {
                let (sx, sy) = self.source_coords(x, y, width, height);
                // 범위를 벗어나면 건너뛴다. 정상 경로에서는 발생하지 않지만, 크기가
                // 어긋난 입력에서 패닉하지 않게 한다.
                if sx >= width || sy >= height {
                    continue;
                }
                let src = ((sy * width + sx) * 4) as usize;
                let dst = ((y * out_w + x) * 4) as usize;
                out[dst..dst + 4].copy_from_slice(&pixels[src..src + 4]);
            }
        }
        (out, out_w, out_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `flip = 0`은 항등이어야 한다.
    #[test]
    fn flip_zero_is_identity() {
        let o = Orientation::from_libraw_flip(0);
        assert!(o.is_identity());
        assert_eq!(o, Orientation::NORMAL);
        assert_eq!(o.output_size(100, 50), (100, 50));
    }

    /// 비트필드 해석이 dcraw 규약과 맞아야 한다.
    ///
    /// 이 대응이 틀리면 이미지가 엉뚱한 방향으로 돌아간다. 값을 고정해 둔다.
    #[test]
    fn libraw_flip_bits_map_to_transform() {
        // 3 = 1|2 → 좌우·상하 모두 뒤집기 = 180도
        let o = Orientation::from_libraw_flip(3);
        assert!(!o.swap_xy && o.flip_x && o.flip_y, "{o:?}");

        // 5 = 1|4 → 교환 + 좌우 뒤집기 = 90도 반시계
        let o = Orientation::from_libraw_flip(5);
        assert!(o.swap_xy && o.flip_x && !o.flip_y, "{o:?}");

        // 6 = 2|4 → 교환 + 상하 뒤집기 = 90도 시계
        let o = Orientation::from_libraw_flip(6);
        assert!(o.swap_xy && !o.flip_x && o.flip_y, "{o:?}");
    }

    /// 범위를 벗어난 값은 항등으로 본다.
    ///
    /// 방향을 모를 때 원본 그대로 두는 것이 임의로 회전시키는 것보다 안전하다.
    #[test]
    fn out_of_range_flip_falls_back_to_identity() {
        assert!(Orientation::from_libraw_flip(8).is_identity());
        assert!(Orientation::from_libraw_flip(u32::MAX).is_identity());
    }

    /// 90도 계열에서 폭과 높이가 뒤바뀌어야 한다.
    #[test]
    fn quarter_turns_swap_dimensions() {
        for flip in [5u32, 6] {
            let o = Orientation::from_libraw_flip(flip);
            assert_eq!(o.output_size(100, 50), (50, 100), "flip {flip}");
        }
        // 180도는 크기가 그대로다.
        assert_eq!(
            Orientation::from_libraw_flip(3).output_size(100, 50),
            (100, 50)
        );
    }

    /// 항등 변환은 버퍼를 복사하지 않고 그대로 돌려준다.
    #[test]
    fn identity_returns_input_unchanged() {
        let pixels: Vec<u8> = (0..(4 * 2 * 4) as u8).collect();
        let (out, w, h) = Orientation::NORMAL.apply_rgba8(pixels.clone(), 4, 2);
        assert_eq!(out, pixels);
        assert_eq!((w, h), (4, 2));
    }

    /// 180도 회전은 픽셀 순서를 완전히 뒤집는다.
    #[test]
    fn half_turn_reverses_pixels() {
        // 2x1 이미지: 픽셀 A(1,2,3,4), B(5,6,7,8)
        let pixels = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let (out, w, h) = Orientation::from_libraw_flip(3).apply_rgba8(pixels, 2, 1);
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![5, 6, 7, 8, 1, 2, 3, 4]);
    }

    /// 90도 시계 회전에서 좌상단 픽셀이 우상단으로 가야 한다.
    ///
    /// 회전 방향이 반대면 이 테스트가 잡는다. 부호를 눈으로 확인하기 어려운 부분이다.
    #[test]
    fn clockwise_quarter_turn_moves_corner() {
        // 2x1 이미지: (0,0)=A, (1,0)=B
        let pixels = vec![10u8, 0, 0, 255, 20, 0, 0, 255];
        let o = Orientation::from_libraw_flip(6); // 90도 시계
        let (out, w, h) = o.apply_rgba8(pixels, 2, 1);
        assert_eq!((w, h), (1, 2), "폭과 높이가 뒤바뀐다");
        // 시계 방향으로 돌리면 원본의 왼쪽(A)이 위로 간다.
        assert_eq!(out[0], 10, "출력 (0,0)은 원본 A여야 한다");
        assert_eq!(out[4], 20, "출력 (0,1)은 원본 B여야 한다");
    }

    /// 변환 후 모든 출력 픽셀이 채워져야 한다 — 빈 자리가 없어야 한다.
    ///
    /// gather 방식을 택한 이유가 이것이다. scatter라면 반올림이나 계산 오류가 빈
    /// 픽셀로 나타나는데, 그것은 이미지에 검은 점으로 보인다.
    #[test]
    fn every_output_pixel_is_written() {
        let (w, h) = (7u32, 3u32);
        // 알파를 표식으로 쓴다. 채워지지 않은 픽셀은 0으로 남는다.
        let pixels: Vec<u8> = (0..(w * h))
            .flat_map(|i| [(i % 251) as u8, 0, 0, 255])
            .collect();

        for flip in 0..8u32 {
            let o = Orientation::from_libraw_flip(flip);
            let (out, ow, oh) = o.apply_rgba8(pixels.clone(), w, h);
            assert_eq!(out.len(), (ow * oh * 4) as usize, "flip {flip}");
            let unwritten = out.as_chunks::<4>().0.iter().filter(|p| p[3] == 0).count();
            assert_eq!(unwritten, 0, "flip {flip}에서 채워지지 않은 픽셀이 있다");
        }
    }

    /// 같은 변환을 두 번 적용하면 원본으로 돌아오는 경우가 있어야 한다.
    ///
    /// 180도와 각 축 반전은 자기 역변환이다. 좌표 계산의 대칭성을 검증한다.
    #[test]
    fn self_inverse_transforms_round_trip() {
        let (w, h) = (5u32, 4u32);
        let pixels: Vec<u8> = (0..(w * h))
            .flat_map(|i| [(i % 251) as u8, (i % 97) as u8, (i % 53) as u8, 255])
            .collect();

        // 3 = 180도, 1 = 좌우 반전, 2 = 상하 반전. 모두 자기 역변환이다.
        for flip in [1u32, 2, 3] {
            let o = Orientation::from_libraw_flip(flip);
            let (once, w1, h1) = o.apply_rgba8(pixels.clone(), w, h);
            let (twice, w2, h2) = o.apply_rgba8(once, w1, h1);
            assert_eq!((w2, h2), (w, h), "flip {flip}");
            assert_eq!(twice, pixels, "flip {flip}은 자기 역변환이어야 한다");
        }
    }

    /// 정규 좌표 순방향은 픽셀 역방향(source_coords)과 맞고, 합성은 차례 적용과 같다.
    #[test]
    fn forward_matches_pixels_and_composition_is_closed() {
        for o in Orientation::all() {
            assert_eq!(Orientation::from_libraw_flip(o.to_libraw_flip()), o);
            let (w, h) = (4u32, 2u32);
            let (ow, oh) = o.output_size(w, h);
            for y in 0..oh {
                for x in 0..ow {
                    let (sx, sy) = o.source_coords(x, y, w, h);
                    let center = [(sx as f32 + 0.5) / w as f32, (sy as f32 + 0.5) / h as f32];
                    let f = o.forward(center);
                    assert!((f[0] - (x as f32 + 0.5) / ow as f32).abs() < 1e-6, "{o:?}");
                    assert!((f[1] - (y as f32 + 0.5) / oh as f32).abs() < 1e-6, "{o:?}");
                    assert_eq!(o.inverse(f), center);
                }
            }
            for next in Orientation::all() {
                let p = [0.25, 0.625];
                assert_eq!(o.then(next).forward(p), next.forward(o.forward(p)));
            }
        }
        let cw = Orientation::ROTATE_CW;
        assert_eq!(cw.then(cw).then(cw).then(cw), Orientation::NORMAL);
        assert_eq!(cw.then(Orientation::ROTATE_CCW), Orientation::NORMAL);
        assert_eq!(cw.then(cw), Orientation::from_libraw_flip(3));
        assert!(!cw.is_reflection() && Orientation::FLIP_HORIZONTAL.is_reflection());
        // 시계 방향 90°: 원본의 왼쪽 아래가 출력의 왼쪽 위다.
        assert_eq!(cw.forward([0.0, 1.0]), [0.0, 0.0]);
    }
}
