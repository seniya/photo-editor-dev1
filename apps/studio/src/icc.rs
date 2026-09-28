//! 내장 ICC 프로파일의 행렬·TRC 해석(roadmap_132 G4b). JPEG·TIFF를 올바른 색으로 연다.
//!
//! RGB 행렬/TRC 프로파일(Adobe RGB·Display P3·ProPhoto 등 대부분의 사진 프로파일)만 다룬다.
//! 채널 TRC(`curv` 감마·표, `para` 함수 0~4)로 선형 프로파일 RGB를 얻고, 원색 행렬(rXYZ·gXYZ·bXYZ,
//! PCS D50)과 Bradford D50→D65 적응으로 선형 sRGB(D65) 행렬을 만든다. 화소는 선형 프로파일 RGB로
//! 두고 이 행렬을 현상 색 행렬에 넣어, 넓은 색역도 끝의 색역 맞춤 전까지 잘리지 않게 한다.
//! LUT 기반(A2B)·CMYK·Lab 프로파일은 `None`으로 두고 sRGB로 가정한다.

/// 한 채널의 전달 곡선.
#[derive(Clone, Debug, PartialEq)]
enum Trc {
    Gamma(f32),
    /// 0~1 균등 표본 표(선형 보간).
    Table(Vec<f32>),
    /// ICC parametricCurveType 함수 0~4의 매개변수 [g, a, b, c, d, e, f].
    Parametric(u16, [f32; 7]),
}

impl Trc {
    /// 부호화 값(0~1)을 선형 값으로.
    fn eval(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Trc::Gamma(g) => x.powf(*g),
            Trc::Table(t) => {
                let p = x * (t.len() - 1) as f32;
                let i = (p.floor() as usize).min(t.len() - 2);
                let f = p - i as f32;
                t[i] + (t[i + 1] - t[i]) * f
            }
            Trc::Parametric(kind, [g, a, b, c, d, e, f]) => match kind {
                0 => x.powf(*g),
                1 => {
                    if x >= -b / a {
                        (a * x + b).powf(*g)
                    } else {
                        0.0
                    }
                }
                2 => {
                    if x >= -b / a {
                        (a * x + b).powf(*g) + c
                    } else {
                        *c
                    }
                }
                3 => {
                    if x >= *d {
                        (a * x + b).powf(*g)
                    } else {
                        c * x
                    }
                }
                _ => {
                    if x >= *d {
                        (a * x + b).powf(*g) + e
                    } else {
                        c * x + f
                    }
                }
            },
        }
        .max(0.0)
    }
}

/// 해석한 RGB 프로파일.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    trc: [Trc; 3],
    /// 선형 프로파일 RGB → 선형 sRGB(D65), 행 우선 3×3.
    pub to_srgb: [f32; 9],
}

impl Profile {
    /// 채널 `c`의 부호화 값(0~1)을 선형 프로파일 값으로.
    pub fn linear(&self, c: usize, x: f32) -> f32 {
        self.trc[c].eval(x)
    }

    /// sRGB와 사실상 같은가(행렬이 항등에 가깝고 TRC가 sRGB 곡선에 가깝다). 참이면 기존 경로를 쓴다.
    pub fn is_srgb_like(&self) -> bool {
        let id = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let matrix = self
            .to_srgb
            .iter()
            .zip(id)
            .all(|(a, b)| (a - b).abs() < 0.02);
        let srgb = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let curve = (0..3).all(|c| {
            (1..10).all(|i| (self.linear(c, i as f32 / 10.0) - srgb(i as f32 / 10.0)).abs() < 0.01)
        });
        matrix && curve
    }
}

/// 빅엔디언 u32.
fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// s15Fixed16.
fn s15(b: &[u8], at: usize) -> Option<f32> {
    Some(be32(b, at)? as i32 as f32 / 65536.0)
}

/// 태그 표에서 서명의 (위치, 크기)를 찾는다.
fn tag(icc: &[u8], signature: &[u8; 4]) -> Option<(usize, usize)> {
    let count = be32(icc, 128)? as usize;
    (0..count.min(100)).find_map(|i| {
        let at = 132 + i * 12;
        (icc.get(at..at + 4)? == signature)
            .then(|| Some((be32(icc, at + 4)? as usize, be32(icc, at + 8)? as usize)))?
    })
}

/// XYZ 태그(첫 값).
fn xyz(icc: &[u8], signature: &[u8; 4]) -> Option<[f32; 3]> {
    let (at, _) = tag(icc, signature)?;
    (icc.get(at..at + 4)? == b"XYZ ").then_some(())?;
    Some([s15(icc, at + 8)?, s15(icc, at + 12)?, s15(icc, at + 16)?])
}

/// TRC 태그.
fn trc(icc: &[u8], signature: &[u8; 4]) -> Option<Trc> {
    let (at, size) = tag(icc, signature)?;
    let body = icc.get(at..at.checked_add(size)?)?;
    match body.get(..4)? {
        b"curv" => {
            let n = be32(body, 8)? as usize;
            match n {
                0 => Some(Trc::Gamma(1.0)),
                1 => Some(Trc::Gamma(
                    f32::from(u16::from_be_bytes(body.get(12..14)?.try_into().ok()?)) / 256.0,
                )),
                _ if n <= 65536 => {
                    let t: Option<Vec<f32>> = (0..n)
                        .map(|i| {
                            let v = u16::from_be_bytes(
                                body.get(12 + i * 2..14 + i * 2)?.try_into().ok()?,
                            );
                            Some(f32::from(v) / 65535.0)
                        })
                        .collect();
                    Some(Trc::Table(t?))
                }
                _ => None,
            }
        }
        b"para" => {
            let kind = u16::from_be_bytes(body.get(8..10)?.try_into().ok()?);
            let count = [1, 3, 4, 5, 7].get(kind as usize)?;
            let mut p = [0.0f32; 7];
            for (i, slot) in p.iter_mut().take(*count).enumerate() {
                *slot = s15(body, 12 + i * 4)?;
            }
            Some(Trc::Parametric(kind, p))
        }
        _ => None,
    }
}

/// 3×3 곱(행 우선).
fn mul(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    std::array::from_fn(|i| (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum())
}

/// ICC 바이트를 해석한다. RGB 행렬/TRC가 아니면 `None`.
pub fn parse(icc: &[u8]) -> Option<Profile> {
    if icc.len() < 132 || icc.get(36..40)? != b"acsp" || icc.get(16..20)? != b"RGB " {
        return None;
    }
    let [r, g, b] = [xyz(icc, b"rXYZ")?, xyz(icc, b"gXYZ")?, xyz(icc, b"bXYZ")?];
    let trc = [trc(icc, b"rTRC")?, trc(icc, b"gTRC")?, trc(icc, b"bTRC")?];
    // 열이 원색인 행렬(프로파일 RGB → XYZ D50).
    let to_xyz = [r[0], g[0], b[0], r[1], g[1], b[1], r[2], g[2], b[2]];
    // Bradford D50 → D65.
    let bradford = [
        0.955_576_6,
        -0.023_039_3,
        0.063_163_6,
        -0.028_289_5,
        1.009_941_6,
        0.021_007_7,
        0.012_298_2,
        -0.020_483,
        1.329_909_8,
    ];
    // XYZ(D65) → 선형 sRGB.
    let to_srgb = [
        3.240_454_2,
        -1.537_138_5,
        -0.498_531_4,
        -0.969_266,
        1.876_010_8,
        0.041_556,
        0.055_643_4,
        -0.204_025_9,
        1.057_225_2,
    ];
    Some(Profile {
        trc,
        to_srgb: mul(&to_srgb, &mul(&bradford, &to_xyz)),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 원색(D50 적응)과 감마로 최소 ICC를 만든다.
    pub(crate) fn profile(primaries: [[f32; 3]; 3], gamma: f32) -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[16..20].copy_from_slice(b"RGB ");
        b[36..40].copy_from_slice(b"acsp");
        let tags: [&[u8; 4]; 6] = [b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"];
        b.extend_from_slice(&(tags.len() as u32).to_be_bytes());
        let table = 132 + tags.len() * 12;
        let mut data = Vec::new();
        let mut entries = Vec::new();
        for (i, sig) in tags.iter().enumerate() {
            let offset = table + data.len();
            if i < 3 {
                data.extend_from_slice(b"XYZ \0\0\0\0");
                for v in primaries[i] {
                    data.extend_from_slice(&((v * 65536.0).round() as i32).to_be_bytes());
                }
            } else {
                data.extend_from_slice(b"curv\0\0\0\0");
                data.extend_from_slice(&1u32.to_be_bytes());
                data.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
                data.extend_from_slice(&[0, 0]);
            }
            entries.push((*sig, offset, table + data.len() - offset));
        }
        for (sig, offset, size) in entries {
            b.extend_from_slice(sig);
            b.extend_from_slice(&(offset as u32).to_be_bytes());
            b.extend_from_slice(&(size as u32).to_be_bytes());
        }
        b.extend_from_slice(&data);
        b
    }

    /// sRGB 원색(D50 적응)은 항등 행렬에 가깝고, Adobe RGB 초록은 sRGB 밖(음수 성분)으로 나온다.
    #[test]
    fn srgb_is_identity_and_adobe_green_is_wider() {
        let srgb = parse(&profile(
            [
                [0.4361, 0.2225, 0.0139],
                [0.3851, 0.7169, 0.0971],
                [0.1431, 0.0606, 0.7141],
            ],
            2.2,
        ))
        .unwrap();
        for (a, b) in srgb
            .to_srgb
            .iter()
            .zip([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])
        {
            assert!((a - b).abs() < 0.01, "{:?}", srgb.to_srgb);
        }
        assert!((srgb.linear(0, 0.5) - 0.5f32.powf(2.2)).abs() < 1e-3);
        let adobe = parse(&profile(
            [
                [0.6097, 0.3111, 0.0195],
                [0.2053, 0.6257, 0.0609],
                [0.1492, 0.0632, 0.7446],
            ],
            2.2,
        ))
        .unwrap();
        // 순수 초록(0,1,0)의 sRGB 빨강·파랑 성분이 음수다.
        assert!(
            adobe.to_srgb[1] < -0.1 && adobe.to_srgb[7] < 0.0,
            "{:?}",
            adobe.to_srgb
        );
        assert!(!adobe.is_srgb_like());
        assert!(parse(b"junk").is_none());
    }
}
