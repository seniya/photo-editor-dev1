//! 출력 색공간(G3): sRGB·Display P3·Adobe RGB(1998).
//!
//! 현상 결과는 선형 sRGB(D65)로 계산한다. 출력 공간이 sRGB가 아니면 셰이더가 색역 맞춤 **앞에서**
//! 목표 원색으로 옮기므로 sRGB 밖의 색(P3·Adobe RGB 안쪽)을 잘라내지 않는다. 파일에는 그 공간의
//! ICC 프로파일을 넣는다. 모든 공간이 D65 백색이라 회색·휘도는 옮겨도 그대로다.

/// 출력 파일의 색공간.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutputSpace {
    /// sRGB IEC 61966-2.1(기본값, 화면과 같은 공간).
    #[default]
    Srgb,
    /// Display P3: DCI-P3 원색, D65 백색, sRGB 전달 함수.
    DisplayP3,
    /// Adobe RGB (1998): 넓은 녹색, 감마 563/256.
    AdobeRgb,
}

/// 전달 함수(부호화 곡선).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    /// sRGB 조각별 곡선.
    Srgb,
    /// 순수 감마(부호화 = 선형^(1/γ)).
    Gamma(f64),
}

/// D65 백색 xy 색도.
const D65: [f64; 2] = [0.3127, 0.3290];
/// ICC PCS 백색(D50) XYZ.
const D50_XYZ: [f64; 3] = [0.9642, 1.0, 0.8249];
/// Adobe RGB 감마(563/256).
const ADOBE_GAMMA: f64 = 563.0 / 256.0;

impl OutputSpace {
    /// 모든 공간(선택 목록 순서).
    pub const ALL: [Self; 3] = [Self::Srgb, Self::DisplayP3, Self::AdobeRgb];

    /// 화면·파일에 쓰는 이름.
    pub fn label(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB",
            Self::DisplayP3 => "Display P3",
            Self::AdobeRgb => "Adobe RGB (1998)",
        }
    }

    /// 원색 xy 색도(R, G, B).
    fn primaries(self) -> [[f64; 2]; 3] {
        match self {
            Self::Srgb => [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
            Self::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
            Self::AdobeRgb => [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]],
        }
    }

    /// 전달 함수.
    pub fn transfer(self) -> Transfer {
        match self {
            Self::Srgb | Self::DisplayP3 => Transfer::Srgb,
            Self::AdobeRgb => Transfer::Gamma(ADOBE_GAMMA),
        }
    }

    /// 선형 공간 RGB → XYZ(D65), 행 우선.
    pub fn to_xyz(self) -> [[f64; 3]; 3] {
        rgb_to_xyz(self.primaries(), D65)
    }

    /// 선형 sRGB → 선형 목표 공간 행렬(행 우선). sRGB면 항등이다.
    pub fn from_srgb(self) -> [[f64; 3]; 3] {
        if self == Self::Srgb {
            return IDENTITY;
        }
        mul(&invert(&self.to_xyz()), &Self::Srgb.to_xyz())
    }

    /// 선형 값(0~1)을 부호화한다.
    pub fn encode(self, linear: f64) -> f64 {
        let x = linear.clamp(0.0, 1.0);
        match self.transfer() {
            Transfer::Srgb => {
                if x <= 0.003_130_8 {
                    x * 12.92
                } else {
                    1.055 * x.powf(1.0 / 2.4) - 0.055
                }
            }
            Transfer::Gamma(g) => x.powf(1.0 / g),
        }
    }

    /// 이 공간의 ICC v2 디스플레이 프로파일(행렬/TRC). D50 적응은 Bradford다.
    pub fn icc_profile(self) -> Vec<u8> {
        let adapted = mul(&bradford(D65_XYZ, D50_XYZ), &self.to_xyz());
        let column = |c: usize| [adapted[0][c], adapted[1][c], adapted[2][c]];
        let trc = match self.transfer() {
            Transfer::Srgb => curve_tag(&srgb_curve()),
            Transfer::Gamma(g) => {
                let mut t = tag_header(b"curv");
                t.extend_from_slice(&1u32.to_be_bytes());
                t.extend_from_slice(&((g * 256.0).round() as u16).to_be_bytes());
                t
            }
        };
        let tags: Vec<([u8; 4], Vec<u8>)> = vec![
            (*b"desc", desc_tag(self.label())),
            (*b"cprt", text_tag("No copyright, use freely")),
            (*b"wtpt", xyz_tag(D50_XYZ)),
            (*b"rXYZ", xyz_tag(column(0))),
            (*b"gXYZ", xyz_tag(column(1))),
            (*b"bXYZ", xyz_tag(column(2))),
            (*b"rTRC", trc.clone()),
            (*b"gTRC", trc.clone()),
            (*b"bTRC", trc),
        ];
        build_profile(&tags)
    }
}

/// 3×3 항등.
const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// D65 백색 XYZ(Y = 1).
const D65_XYZ: [f64; 3] = [D65[0] / D65[1], 1.0, (1.0 - D65[0] - D65[1]) / D65[1]];

/// xy 색도를 Y = 1 XYZ로.
fn xy_to_xyz([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// 원색과 백색 색도로 RGB → XYZ 행렬을 만든다(백색 RGB(1,1,1) → 백색 XYZ).
fn rgb_to_xyz(primaries: [[f64; 2]; 3], white: [f64; 2]) -> [[f64; 3]; 3] {
    let cols = primaries.map(xy_to_xyz);
    let m = [
        [cols[0][0], cols[1][0], cols[2][0]],
        [cols[0][1], cols[1][1], cols[2][1]],
        [cols[0][2], cols[1][2], cols[2][2]],
    ];
    let s = apply(&invert(&m), xy_to_xyz(white));
    std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] * s[c]))
}

/// Bradford 색순응 행렬(src 백색 → dst 백색).
fn bradford(src: [f64; 3], dst: [f64; 3]) -> [[f64; 3]; 3] {
    const M: [[f64; 3]; 3] = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    let s = apply(&M, src);
    let d = apply(&M, dst);
    let scale: [[f64; 3]; 3] =
        std::array::from_fn(|r| std::array::from_fn(|c| if r == c { d[r] / s[r] } else { 0.0 }));
    mul(&invert(&M), &mul(&scale, &M))
}

/// 행렬 × 벡터.
fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| (0..3).map(|k| m[r][k] * v[k]).sum())
}

/// 행렬 곱.
pub fn mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// 3×3 역행렬(여인수 전개). 원색 행렬은 항상 가역이다.
fn invert(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let cof = |r: usize, c: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * cof(0, c)).sum();
    std::array::from_fn(|r| std::array::from_fn(|c| cof(c, r) / det))
}

/// sRGB 역전달 곡선 1024점(부호화 → 선형, u16).
fn srgb_curve() -> Vec<u16> {
    (0..1024)
        .map(|i| {
            let v = i as f64 / 1023.0;
            let l = if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            (l * 65535.0).round() as u16
        })
        .collect()
}

/// 태그 형식 서명과 예약 4바이트.
fn tag_header(kind: &[u8; 4]) -> Vec<u8> {
    let mut t = kind.to_vec();
    t.extend_from_slice(&[0; 4]);
    t
}

/// s15Fixed16 부호화.
fn s15(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

/// XYZType 태그.
fn xyz_tag(v: [f64; 3]) -> Vec<u8> {
    let mut t = tag_header(b"XYZ ");
    for c in v {
        t.extend_from_slice(&s15(c));
    }
    t
}

/// curveType 태그(표 곡선).
fn curve_tag(points: &[u16]) -> Vec<u8> {
    let mut t = tag_header(b"curv");
    t.extend_from_slice(&(points.len() as u32).to_be_bytes());
    for p in points {
        t.extend_from_slice(&p.to_be_bytes());
    }
    t
}

/// textType 태그(ASCII, NUL 종료).
fn text_tag(text: &str) -> Vec<u8> {
    let mut t = tag_header(b"text");
    t.extend_from_slice(text.as_bytes());
    t.push(0);
    t
}

/// ICC v2 textDescriptionType 태그(ASCII만, 유니코드·스크립트 코드는 비움).
fn desc_tag(text: &str) -> Vec<u8> {
    let mut t = tag_header(b"desc");
    t.extend_from_slice(&(text.len() as u32 + 1).to_be_bytes());
    t.extend_from_slice(text.as_bytes());
    t.push(0);
    // 유니코드 언어 코드·개수, 스크립트 코드 코드·개수, 67바이트 스크립트 설명.
    t.extend_from_slice(&[0; 4 + 4 + 2 + 1 + 67]);
    t
}

/// 헤더·태그 표·태그 자료를 이어 붙인다. 태그는 4바이트 경계에 둔다.
fn build_profile(tags: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let table_end = 128 + 4 + tags.len() * 12;
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for (sig, body) in tags {
        while !(table_end + data.len()).is_multiple_of(4) {
            data.push(0);
        }
        entries.push((*sig, table_end + data.len(), body.len()));
        data.extend_from_slice(body);
    }
    while !(table_end + data.len()).is_multiple_of(4) {
        data.push(0);
    }
    let size = table_end + data.len();
    let mut b = Vec::with_capacity(size);
    b.extend_from_slice(&(size as u32).to_be_bytes());
    b.extend_from_slice(&[0; 4]); // CMM
    b.extend_from_slice(&0x0210_0000u32.to_be_bytes()); // 버전 2.1
    b.extend_from_slice(b"mntr");
    b.extend_from_slice(b"RGB ");
    b.extend_from_slice(b"XYZ ");
    // 생성 일시(고정: 결과를 결정적으로 유지한다).
    for v in [2026u16, 9, 28, 0, 0, 0] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(b"acsp");
    b.extend_from_slice(&[0; 4 + 4 + 4 + 4 + 8 + 4]); // 플랫폼·플래그·제조사·모델·속성·의도
    for c in D50_XYZ {
        b.extend_from_slice(&s15(c));
    }
    b.extend_from_slice(&[0; 4 + 16 + 28]); // 생성자·ID·예약
    debug_assert_eq!(b.len(), 128);
    b.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    for (sig, offset, len) in entries {
        b.extend_from_slice(&sig);
        b.extend_from_slice(&(offset as u32).to_be_bytes());
        b.extend_from_slice(&(len as u32).to_be_bytes());
    }
    b.extend_from_slice(&data);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 두 행렬이 허용 오차 안에서 같은지 확인한다.
    fn close(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3], eps: f64) -> bool {
        (0..3).all(|r| (0..3).all(|c| (a[r][c] - b[r][c]).abs() < eps))
    }

    /// sRGB 원색 행렬이 IEC 61966-2.1 값과 맞는다.
    #[test]
    fn srgb_matrix_matches_standard() {
        let m = OutputSpace::Srgb.to_xyz();
        let expected = [
            [0.4124, 0.3576, 0.1805],
            [0.2126, 0.7152, 0.0722],
            [0.0193, 0.1192, 0.9505],
        ];
        assert!(close(&m, &expected, 2e-4), "{m:?}");
    }

    /// 알려진 sRGB → P3·Adobe RGB 행렬과 같고, 백색은 백색으로 간다.
    #[test]
    fn conversion_matrices_match_references_and_keep_white() {
        let p3 = OutputSpace::DisplayP3.from_srgb();
        let p3_ref = [
            [0.822_462, 0.177_538, 0.0],
            [0.033_194, 0.966_806, 0.0],
            [0.017_083, 0.072_397, 0.910_520],
        ];
        assert!(close(&p3, &p3_ref, 5e-4), "{p3:?}");
        let adobe = OutputSpace::AdobeRgb.from_srgb();
        let adobe_ref = [
            [0.715_163, 0.284_837, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.041_171, 0.958_830],
        ];
        assert!(close(&adobe, &adobe_ref, 5e-4), "{adobe:?}");
        for space in OutputSpace::ALL {
            let w = apply(&space.from_srgb(), [1.0; 3]);
            assert!(w.iter().all(|v| (v - 1.0).abs() < 1e-9), "{space:?} {w:?}");
        }
        assert_eq!(OutputSpace::Srgb.from_srgb(), IDENTITY);
    }

    /// 전달 함수: sRGB·P3는 같은 곡선, Adobe RGB는 감마 2.2 근방.
    #[test]
    fn transfer_functions_encode_mid_gray() {
        let s = OutputSpace::Srgb.encode(0.18);
        assert!((s - 0.461_356).abs() < 1e-5);
        assert_eq!(OutputSpace::DisplayP3.encode(0.18), s);
        let a = OutputSpace::AdobeRgb.encode(0.18);
        assert!((a - 0.18f64.powf(256.0 / 563.0)).abs() < 1e-12);
        assert_eq!(OutputSpace::AdobeRgb.encode(2.0), 1.0);
        assert_eq!(OutputSpace::AdobeRgb.encode(-1.0), 0.0);
    }

    /// 프로파일 구조: 크기·서명·태그 경계·원색 합이 D50 백색.
    #[test]
    fn icc_profile_is_well_formed() {
        for space in OutputSpace::ALL {
            let icc = space.icc_profile();
            let be = |at: usize| u32::from_be_bytes(icc[at..at + 4].try_into().unwrap());
            assert_eq!(be(0) as usize, icc.len());
            assert_eq!(&icc[36..40], b"acsp");
            assert_eq!(&icc[16..20], b"RGB ");
            let count = be(128) as usize;
            assert_eq!(count, 9);
            let mut sum = [0.0; 3];
            for i in 0..count {
                let at = 132 + i * 12;
                let (offset, len) = (be(at + 4) as usize, be(at + 8) as usize);
                assert_eq!(offset % 4, 0);
                assert!(offset + len <= icc.len());
                if icc[at..at + 4].ends_with(b"XYZ") && icc[at] != b'w' {
                    for (c, s) in sum.iter_mut().enumerate() {
                        let v = i32::from_be_bytes(
                            icc[offset + 8 + c * 4..offset + 12 + c * 4]
                                .try_into()
                                .unwrap(),
                        );
                        *s += v as f64 / 65536.0;
                    }
                }
            }
            for (s, w) in sum.iter().zip(D50_XYZ) {
                assert!((s - w).abs() < 1e-3, "{space:?} {sum:?}");
            }
        }
    }
}
