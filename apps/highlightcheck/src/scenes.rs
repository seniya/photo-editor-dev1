//! 합성 장면 — 화이트 레벨을 넘는 밝기를 가진 입력을 만든다.
//!
//! ## 왜 합성인가
//!
//! 실제 사진으로는 하이라이트 복원을 측정할 수 없다. 포화된 화소의 **진짜 밝기가
//! 얼마였는지** 알 방법이 없기 때문이다. 센서가 이미 잘라낸 값만 기록한다.
//!
//! 그래서 순서를 뒤집는다. **먼저 화이트 레벨을 넘는 복사량을 정하고, 그것을 센서가
//! 자르는 과정을 흉내 낸 뒤, 파이프라인이 얼마나 되살리는지 잰다.** 데모자이킹
//! 하네스와 색 하네스가 쓴 것과 같은 발상이다.
//!
//! ## 데모자이킹을 끼우지 않는다
//!
//! 입력을 **채널이 분리된 3채널**로 만든다. CFA로 모자이크하면 데모자이킹 오차가
//! 섞여 하이라이트 처리만 따로 볼 수 없다. 한 번에 여러 단계를 재려 하면 어디가
//! 틀렸는지 알 수 없다.

/// 화이트 레벨. 복사량 1.0이 이 값에 대응한다.
pub const WHITE_LEVEL: u32 = 65535;

/// 합성 장면.
pub struct Scene {
    pub name: &'static str,
    /// 이 장면으로 무엇을 보려는지.
    pub targets: &'static str,
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` 길이의 선형 복사량. **1.0을 넘을 수 있다.**
    pub radiance: Vec<f32>,
    /// 이 장면 조명의 화이트밸런스 승수 (녹색 기준 1.0).
    ///
    /// 센서는 이 승수의 **역수**만큼 낮은 값을 기록한다. 그래서 중성 하이라이트에서도
    /// 채널이 **동시에 포화되지 않는다** — 녹색이 가장 먼저, 적색이 가장 늦게 잘린다.
    /// 이 시차가 복원의 근거이며, 이것이 없으면 복원할 정보 자체가 없다.
    pub wb: [f32; 3],
}

/// 흔한 주광 승수. 실측 코퍼스의 값과 같은 범위다(Canon 2.07/1.18, Sony 2.50/1.26).
const DAYLIGHT_WB: [f32; 3] = [2.0, 1.0, 1.5];

impl Scene {
    /// 대각 로그 램프를 만든다.
    ///
    /// 대각으로 두는 이유는 **화소마다 값이 달라야** 순위 상관이 성립하기 때문이다.
    /// 가로로만 변하면 한 열의 모든 화소가 동순위가 되어 정보가 사라진다.
    ///
    /// 로그로 두는 이유는 밝기를 스톱 단위로 고르게 훑기 위함이다. 선형 램프는
    /// 어두운 쪽에 화소를 거의 쓰지 않는다.
    fn log_ramp(
        name: &'static str,
        targets: &'static str,
        tint: [f32; 3],
        wb: [f32; 3],
        low: f32,
        high: f32,
    ) -> Self {
        const W: u32 = 192;
        const H: u32 = 192;
        let mut radiance = Vec::with_capacity((W * H * 3) as usize);
        // 황금비를 쓰면 x와 y의 기여가 유리수 비로 겹치지 않아 동순위가 거의 없다.
        let span = (W - 1) as f32 + 0.618 * (H - 1) as f32;
        for y in 0..H {
            for x in 0..W {
                let t = (x as f32 + 0.618 * y as f32) / span;
                let level = low * (high / low).powf(t);
                for t in tint {
                    radiance.push(level * t);
                }
            }
        }
        Self {
            name,
            targets,
            width: W,
            height: H,
            radiance,
            wb,
        }
    }

    /// 이 장면이 센서에 기록될 값. 채널별로 화이트 레벨에서 잘린다.
    pub fn sensor(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.radiance.len());
        for (i, &r) in self.radiance.iter().enumerate() {
            let wb = self.wb[i % 3];
            // 센서는 화이트밸런스를 적용하기 **전**의 값을 기록한다. 파이프라인이
            // 나중에 승수를 곱하므로, 여기서는 나눠 두어야 왕복이 맞는다.
            let raw = (r / wb).clamp(0.0, 1.0);
            out.push((raw * WHITE_LEVEL as f32).round() as u16);
        }
        out
    }

    /// 화소마다 몇 개 채널이 포화되었는지 센다 (0~3).
    ///
    /// 구역을 나누는 기준이다. 0개면 복원이 필요 없고, 3개면 정보가 하나도 남지
    /// 않아 **어떤 알고리즘도 복원할 수 없다.** 그 사이가 실제 과제다.
    pub fn clipped_counts(&self) -> Vec<u8> {
        let n = (self.width * self.height) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let mut count = 0u8;
            for c in 0..3 {
                if self.radiance[i * 3 + c] >= self.wb[c] {
                    count += 1;
                }
            }
            out.push(count);
        }
        out
    }

    /// 화소별 참 휘도 (선형).
    pub fn luminance(&self) -> Vec<f64> {
        let n = (self.width * self.height) as usize;
        (0..n)
            .map(|i| {
                let r = f64::from(self.radiance[i * 3]);
                let g = f64::from(self.radiance[i * 3 + 1]);
                let b = f64::from(self.radiance[i * 3 + 2]);
                0.2126 * r + 0.7152 * g + 0.0722 * b
            })
            .collect()
    }
}

/// 측정할 장면 목록.
///
/// 어느 채널이 먼저 잘리느냐로 나눈다. 복원 알고리즘은 **남은 채널**에서 밝기를
/// 추정하므로, 잘리는 순서가 다르면 난이도가 다르다.
pub fn all() -> Vec<Scene> {
    vec![
        // 중성: 녹색이 가장 먼저 잘린다(승수가 1이라 센서값이 가장 크다). 사람이
        // 가장 자주 보는 경우다 — 하늘, 흰 벽, 눈.
        Scene::log_ramp(
            "neutral_ramp",
            "중성 하이라이트 — 녹색이 먼저 잘린다. 가장 흔한 경우",
            [1.0, 1.0, 1.0],
            DAYLIGHT_WB,
            0.05,
            8.0,
        ),
        // 적색이 먼저 잘리는 경우. 노을, 붉은 조명, 피부의 밝은 부분.
        Scene::log_ramp(
            "warm_ramp",
            "따뜻한 하이라이트 — 적색이 먼저 잘린다",
            [3.0, 1.0, 0.4],
            DAYLIGHT_WB,
            0.05,
            8.0,
        ),
        // 청색이 먼저 잘리는 경우. 맑은 하늘, 그늘.
        Scene::log_ramp(
            "cool_ramp",
            "차가운 하이라이트 — 청색이 먼저 잘린다",
            [0.4, 0.9, 2.4],
            DAYLIGHT_WB,
            0.05,
            8.0,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 장면마다 세 구역이 모두 나타나야 한다.
    ///
    /// 한 구역이라도 비면 그 난이도를 측정하지 못한다. 램프의 범위를 잘못 잡으면
    /// 조용히 그렇게 되므로 테스트로 지킨다.
    #[test]
    fn every_scene_covers_all_clipping_zones() {
        for scene in all() {
            let counts = scene.clipped_counts();
            for zone in 0..=3u8 {
                let n = counts.iter().filter(|&&c| c == zone).count();
                assert!(
                    n >= 100,
                    "{}: {zone}개 포화 구역의 화소가 {n}개뿐이다",
                    scene.name
                );
            }
        }
    }

    /// 포화되지 않은 화소는 센서값에 승수를 되곱하면 복사량이 돌아와야 한다.
    ///
    /// 왕복이 맞지 않으면 측정 전체가 무의미하다. 센서 흉내가 파이프라인의 가정과
    /// 어긋나는 것을 잡는다.
    #[test]
    fn unclipped_pixels_round_trip() {
        for scene in all() {
            let raw = scene.sensor();
            let counts = scene.clipped_counts();
            let mut checked = 0;
            for (i, &count) in counts.iter().enumerate() {
                if count != 0 {
                    continue;
                }
                for c in 0..3 {
                    let back = f32::from(raw[i * 3 + c]) / WHITE_LEVEL as f32 * scene.wb[c];
                    let want = scene.radiance[i * 3 + c];
                    assert!(
                        (back - want).abs() < 1e-3,
                        "{} 화소 {i} 채널 {c}: {back} vs {want}",
                        scene.name
                    );
                }
                checked += 1;
            }
            assert!(checked > 100, "{}: 검사한 화소가 너무 적다", scene.name);
        }
    }

    /// 포화된 채널의 센서값은 정확히 화이트 레벨이어야 한다.
    #[test]
    fn clipped_channels_sit_at_white_level() {
        for scene in all() {
            let raw = scene.sensor();
            let n = (scene.width * scene.height) as usize;
            for i in 0..n {
                for c in 0..3 {
                    if scene.radiance[i * 3 + c] >= scene.wb[c] {
                        assert_eq!(
                            u32::from(raw[i * 3 + c]),
                            WHITE_LEVEL,
                            "{} 화소 {i} 채널 {c}",
                            scene.name
                        );
                    }
                }
            }
        }
    }

    /// 장면마다 의도한 채널이 먼저 잘려야 한다.
    #[test]
    fn scenes_clip_the_intended_channel_first() {
        // (장면 이름, 가장 먼저 잘리는 채널)
        for (name, first) in [("neutral_ramp", 1usize), ("warm_ramp", 0), ("cool_ramp", 2)] {
            let scene = all().into_iter().find(|s| s.name == name).expect("장면");
            // 채널별로 몇 화소가 잘렸는지 센다. 가장 많이 잘린 채널이 가장 먼저
            // 잘리기 시작한 채널이다.
            let n = (scene.width * scene.height) as usize;
            let mut per_channel = [0usize; 3];
            for i in 0..n {
                for (c, count) in per_channel.iter_mut().enumerate() {
                    if scene.radiance[i * 3 + c] >= scene.wb[c] {
                        *count += 1;
                    }
                }
            }
            let winner = (0..3).max_by_key(|&c| per_channel[c]).expect("채널");
            assert_eq!(winner, first, "{name}: {per_channel:?}");
        }
    }
}
