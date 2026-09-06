//! RAW 중립 데이터 모델.
//!
//! 특정 디코더(LibRaw, rawler 등)에 종속되지 않는 형태로 센서 원시 데이터와
//! 캘리브레이션 정보를 표현한다. 디코더를 교체해도 이 모델 위쪽 계층은 영향을 받지
//! 않아야 한다는 것이 설계 목표다(project.md §5).
//!
//! 필드 구성은 LibRaw 0.22.2가 실제로 제공하는 값을 확인한 뒤 확정했다(ADR-0004).
//! 디코더 고유의 인코딩(예: LibRaw의 `filters` 비트 코드)은 이 계층에 들어오지
//! 않는다 — 변환은 디코더 백엔드의 책임이다.

/// 컬러 필터 배열 한 칸의 색.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfaColor {
    /// 적색 필터.
    Red,
    /// 녹색 필터.
    Green,
    /// 청색 필터.
    Blue,
    /// 에메랄드 등 4번째 채널. 일부 구형 Sony 센서에 존재한다.
    Emerald,
}

/// 컬러 필터 배열(CFA) 패턴.
///
/// 데모자이킹 알고리즘 선택을 좌우하는 값이다. X-Trans는 2x2 베이어가 아닌 6x6
/// 패턴이라 전용 경로가 필요하므로 별도 배리언트로 구분한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfaPattern {
    /// 2x2 베이어 패턴. 좌상단부터 행 우선(row-major) 순서.
    Bayer([CfaColor; 4]),
    /// Fujifilm X-Trans 6x6 패턴. 행 우선.
    XTrans([CfaColor; 36]),
    /// 컬러 필터가 없는 흑백 센서.
    Monochrome,
    /// 이미 색 분리된 데이터. Foveon 센서나 디모자이크된 linear DNG가 해당한다.
    ///
    /// 이 경우 데모자이킹 단계를 건너뛰어야 한다.
    NoCfa,
}

impl CfaPattern {
    /// 데모자이킹이 필요한 패턴인지 판단한다.
    ///
    /// 파이프라인이 데모자이크 단계를 건너뛸 수 있는지를 이 값으로 결정한다.
    pub fn needs_demosaic(&self) -> bool {
        matches!(self, Self::Bayer(_) | Self::XTrans(_))
    }
}

/// 센서의 유효 이미지 영역.
///
/// RAW 파일의 센서 데이터에는 광학 블랙(optically black) 영역과 정렬용 패딩이 포함되어
/// 있다. 현상 결과로 보여줄 영역은 그 안쪽 일부이며, 이 구조체가 그 경계를 담는다.
/// 마진을 무시하면 이미지 가장자리에 검은 띠가 생긴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveArea {
    /// 유효 영역의 좌측 오프셋 (픽셀).
    pub left: u32,
    /// 유효 영역의 상단 오프셋 (픽셀).
    pub top: u32,
    /// 유효 영역의 폭 (픽셀).
    pub width: u32,
    /// 유효 영역의 높이 (픽셀).
    pub height: u32,
}

/// 위치에 따라 달라지는 블랙 레벨 패턴.
///
/// 일부 카메라는 블랙 레벨을 단일 값이 아니라 **작은 블록 단위 패턴**으로 제공한다.
/// 센서 읽기 회로의 특성이 위치마다 미세하게 다르기 때문이다. 패턴은 이미지 전체에
/// 타일처럼 반복된다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlackPattern {
    rows: u32,
    cols: u32,
    /// `rows * cols` 개의 값, 행 우선.
    values: Vec<u32>,
}

impl BlackPattern {
    /// 패턴을 만든다. 치수와 값 개수가 맞지 않으면 `None`.
    pub fn new(rows: u32, cols: u32, values: Vec<u32>) -> Option<Self> {
        if rows == 0 || cols == 0 {
            return None;
        }
        if values.len() != rows as usize * cols as usize {
            return None;
        }
        Some(Self { rows, cols, values })
    }

    /// 패턴 행 수.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// 패턴 열 수.
    pub fn cols(&self) -> u32 {
        self.cols
    }

    /// 지정한 센서 좌표에 적용할 값을 반환한다.
    ///
    /// 패턴은 이미지 전체에 반복되므로 좌표를 패턴 크기로 나눈 나머지를 쓴다.
    pub fn at(&self, row: u32, col: u32) -> u32 {
        let r = (row % self.rows) as usize;
        let c = (col % self.cols) as usize;
        self.values[r * self.cols as usize + c]
    }

    /// 패턴 값 전체를 행 우선으로 반환한다.
    pub fn values(&self) -> &[u32] {
        &self.values
    }

    /// 모든 칸이 같은 값이면 그 값을 반환한다.
    ///
    /// 실측 결과 이런 패턴이 흔하다 — Leica SL2의 2x2는 네 칸이 모두 511이고
    /// Fujifilm X-T50의 6x6은 서른여섯 칸이 모두 1020이다. **패턴의 형태를 하고
    /// 있지만 위치 정보를 담고 있지 않다.**
    ///
    /// 이를 구별하면 소비자가 위치별 조회를 건너뛸 수 있다. 조회 자체는 싸 보이지만
    /// 데모자이킹이 출력 화소마다 이웃을 스무 번 넘게 읽고 그 표본마다 부르기 때문에
    /// 실측에서 렌더링이 1.5~1.7배 느려졌다
    /// ([phase0-benchmark §5.4](../../../docs/validation/phase0-benchmark.md)).
    ///
    /// 빈 패턴은 [`Self::new`]가 거부하므로 여기서 `None`이 되는 경우는 값이 실제로
    /// 다를 때뿐이다.
    pub fn uniform_value(&self) -> Option<u32> {
        let first = *self.values.first()?;
        self.values.iter().all(|v| *v == first).then_some(first)
    }
}

/// 블랙 레벨 — 센서가 빛을 받지 않았을 때의 기준값.
///
/// 이 값을 빼지 않으면 검은 부분이 들리고 대비가 잘못 계산된다.
///
/// # 두 가지 형태
///
/// 카메라에 따라 블랙 레벨이 **단일 값**으로 오기도 하고 **2D 패턴**으로 오기도 한다.
/// 실측 결과 Nikon Z8은 단일 값 1008이었고, Leica SL2와 DJI FC6310의 DNG는 단일 값이
/// 0이면서 2x2 패턴에 511과 3198을 담고 있었다. 후자에서 패턴을 무시하면 **차감이 전혀
/// 일어나지 않아** 검은 부분이 그대로 들린다.
///
/// 따라서 패턴이 있으면 패턴이 스칼라를 대신하며, 채널별 보정값은 그 위에 더해진다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlackLevel {
    /// 모든 위치에 공통으로 적용되는 블랙 레벨. 패턴이 있으면 패턴이 이를 대신한다.
    pub global: u32,
    /// 채널별 추가 보정값. CFA 채널 순서와 대응하며 항상 더해진다.
    pub per_channel: [u32; 4],
    /// 위치별 블랙 레벨 패턴. 없으면 `global`을 쓴다.
    pub pattern: Option<BlackPattern>,
}

impl BlackLevel {
    /// 패턴 없이 단일 값과 채널별 보정만 갖는 블랙 레벨을 만든다.
    pub fn uniform(global: u32, per_channel: [u32; 4]) -> Self {
        Self {
            global,
            per_channel,
            pattern: None,
        }
    }

    /// 위치와 무관하게 쓸 수 있는 단일 기준값이 있으면 반환한다.
    ///
    /// 패턴이 없으면 [`Self::global`]이고, 패턴이 있어도 값이 모두 같으면 그 값이다.
    /// 값이 실제로 위치에 따라 다를 때만 `None`이다.
    ///
    /// **`global`을 그대로 쓰면 안 된다.** 패턴을 담은 파일은 `global`이 0인 경우가
    /// 많다(Leica SL2, DJI FC6310의 DNG가 그렇다). 패턴이 균일하다고 판단해
    /// `global`로 대체하면 차감이 사라져 검은 부분이 들린다.
    pub fn uniform_base(&self) -> Option<u32> {
        match &self.pattern {
            Some(p) => p.uniform_value(),
            None => Some(self.global),
        }
    }

    /// 지정한 채널에 실제로 차감해야 할 블랙 레벨을 반환한다.
    ///
    /// 패턴이 있는 경우 위치 정보가 없으므로 패턴의 평균을 기준으로 삼는다. 정확한
    /// 값이 필요하면 [`Self::at`]을 쓴다. 히스토그램 같은 개략적 용도에서는 평균으로
    /// 충분하다.
    ///
    /// 채널 인덱스가 범위를 벗어나면 채널 보정 없이 기준값만 돌려준다 — 흑백 센서처럼
    /// 채널이 하나뿐인 경우를 호출 측에서 특별 취급하지 않아도 되게 한다.
    pub fn for_channel(&self, channel: usize) -> u32 {
        let base = match &self.pattern {
            Some(p) if !p.values().is_empty() => {
                let sum: u64 = p.values().iter().map(|v| u64::from(*v)).sum();
                (sum / p.values().len() as u64) as u32
            }
            _ => self.global,
        };
        match self.per_channel.get(channel) {
            Some(extra) => base.saturating_add(*extra),
            None => base,
        }
    }

    /// 지정한 센서 좌표와 채널에 차감해야 할 블랙 레벨을 반환한다.
    ///
    /// 패턴이 있으면 그 위치의 값을, 없으면 [`Self::global`]을 기준으로 삼고, 채널별
    /// 보정값을 더한다.
    pub fn at(&self, row: u32, col: u32, channel: usize) -> u32 {
        let base = match &self.pattern {
            Some(p) => p.at(row, col),
            None => self.global,
        };
        match self.per_channel.get(channel) {
            Some(extra) => base.saturating_add(*extra),
            None => base,
        }
    }
}

/// 촬영 시점의 화이트밸런스 계수와 카메라 색공간 변환 행렬.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorCalibration {
    /// 디코더가 반환한 픽셀에 촬영 화이트밸런스가 이미 적용되었는지 여부.
    /// 원래 계수는 진단용으로 보존하며 실제 현상에서는 다시 곱하지 않는다.
    pub white_balance_applied: bool,
    /// 카메라가 기록한 화이트밸런스 계수 (채널별 승수).
    pub camera_multipliers: [f32; 4],
    /// 카메라 기준(주광) 화이트밸런스 계수.
    ///
    /// 촬영 시 계수가 기록되지 않은 파일의 대안이다. 카메라 모델별 표에서 오는 값이며
    /// 장면에 의존하지 않는다.
    ///
    /// 실측에서 Sigma SD1 Merrill의 X3F가 이 경우였다 — 촬영 시 계수가
    /// `[0, 1, 0, 0]`으로 비어 있었다. Foveon은 층마다 감도가 3배까지 다르므로
    /// (층 평균 107.6 / 208.5 / 326.4) 계수 없이 현상하면 색이 무너진다.
    pub reference_multipliers: [f32; 4],
    /// 카메라 색공간 → sRGB 변환 행렬 (3x4, 행 우선).
    ///
    /// 4열인 이유는 4채널 센서(RGBE 등)를 함께 다루기 위함이다. 3채널 센서에서는
    /// 마지막 열이 0이다.
    pub rgb_from_camera: [f32; 12],
}

impl ColorCalibration {
    /// 화이트밸런스 계수가 사용 가능한 값인지 판단한다.
    ///
    /// 일부 파일은 계수가 0이거나 기록되지 않는다. 그 값을 그대로 곱하면 이미지가
    /// 검게 나오므로, 파이프라인은 이 경우 카메라 기본값 대신 다른 추정치를 써야 한다.
    pub fn has_usable_multipliers(&self) -> bool {
        Self::usable(&self.camera_multipliers)
    }

    /// 기준 계수가 사용 가능한 값인지 판단한다.
    pub fn has_usable_reference(&self) -> bool {
        Self::usable(&self.reference_multipliers)
    }

    /// 실제로 곱할 화이트밸런스 계수.
    ///
    /// 이미 촬영 WB가 적용된 픽셀은 중성(모두 1)을 반환한다. 그 외에는
    /// 촬영 시 계수가 있으면 그것을, 없으면 기준 계수를, 둘 다 없으면 중성(모두 1)을
    /// 쓴다. **중성으로 곧장 되돌리면 안 된다** — 채널별 감도가 크게 다른 센서에서는
    /// 중성 승수가 곧 잘못된 색이다. Foveon이 그 경우이며 적색이 음수로 떨어졌다.
    pub fn effective_multipliers(&self) -> [f32; 4] {
        if self.white_balance_applied {
            [1.0; 4]
        } else if self.has_usable_multipliers() {
            self.camera_multipliers
        } else if self.has_usable_reference() {
            self.reference_multipliers
        } else {
            [1.0; 4]
        }
    }

    /// 첫 3채널이 모두 유한하고 양수인지.
    fn usable(m: &[f32; 4]) -> bool {
        m[..3].iter().all(|v| v.is_finite() && *v > 0.0)
    }
}

/// 임베디드 썸네일의 인코딩 형식.
///
/// 그리드 경로가 이 값에 따라 갈린다. JPEG이면 기존 디코더에 그대로 넘길 수 있지만,
/// H.265나 JPEG XL이면 별도의 디코더가 필요하다. 실측 결과 최신 Canon CR3의 대형
/// 프리뷰가 JPEG이 아니었으므로(ADR-0004 §4), 이 구분은 이론이 아니라 실제 문제다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbnailFormat {
    /// JPEG. 별도 디코더 없이 그대로 표시할 수 있다.
    Jpeg,
    /// 비압축 비트맵 (PPM 계열).
    Bitmap,
    /// H.265(HEVC) 코딩. 최신 Canon CR3 등에서 나타난다.
    H265,
    /// JPEG XL.
    JpegXl,
    /// 위 어느 것도 아니거나 판별하지 못한 형식.
    Unknown,
}

impl ThumbnailFormat {
    /// 추가 디코더 없이 곧바로 화면에 그릴 수 있는지 여부.
    ///
    /// 거짓이면 그리드는 이 썸네일을 쓸 수 없고, 센서 데이터에서 프리뷰를 직접
    /// 생성하는 더 비싼 경로로 넘어가야 한다.
    pub fn is_directly_displayable(&self) -> bool {
        matches!(self, Self::Jpeg)
    }
}

/// 임베디드 썸네일 정보.
///
/// 라이브러리 그리드는 이 썸네일을 그대로 쓴다. 수만 장을 전량 현상하는 것은
/// 비현실적이므로, 카메라가 이미 만들어 둔 프리뷰를 재활용하는 것이 유일한 실용적
/// 경로다(project.md §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailInfo {
    /// 썸네일 가로 픽셀 수.
    pub width: u32,
    /// 썸네일 세로 픽셀 수.
    pub height: u32,
    /// 썸네일 데이터의 바이트 길이.
    pub byte_len: u32,
    /// 인코딩 형식.
    pub format: ThumbnailFormat,
}

impl ThumbnailInfo {
    /// 그리드에서 이 썸네일을 곧바로 쓸 수 있는지 여부.
    pub fn is_usable_for_grid(&self) -> bool {
        self.byte_len > 0 && self.format.is_directly_displayable()
    }

    /// 목표 폭의 프리뷰로 쓸 만한지 판단한다.
    ///
    /// [`Self::is_usable_for_grid`]가 "그릴 수 있는가"를 묻는다면, 이것은 **"쓸 만큼
    /// 큰가"** 를 묻는다. 둘은 다르다 — 160x120 썸네일은 그릴 수 있지만 1600px 프리뷰로
    /// 확대하면 뭉개진다.
    ///
    /// 기준을 목표의 절반으로 둔 이유는 2배 확대가 실용적 상한이라는 점이다. 그 이상
    /// 늘리면 센서에서 직접 만드는 편이 낫다 — 느리지만 정확하다.
    ///
    /// 실측 근거: 코퍼스에서 Canon 5D Mark IV의 작은 썸네일이 160x120이고 Sony α1도
    /// 같은 크기의 항목을 갖는다. 그것을 1600px로 늘리면 10배이므로 쓸 수 없다.
    pub fn is_adequate_for_width(&self, target_width: u32) -> bool {
        self.is_usable_for_grid() && self.width * 2 >= target_width
    }
}

/// RAW 파일에서 추출한 메타데이터와 캘리브레이션 정보.
///
/// 센서 픽셀 데이터는 포함하지 않는다. 라이브러리 그리드처럼 메타데이터만 필요한
/// 경로에서 수만 장을 저렴하게 다룰 수 있게 하기 위한 분리다.
#[derive(Debug, Clone, PartialEq)]
pub struct RawMetadata {
    /// 제조사 (정규화된 표기).
    pub make: String,
    /// 모델명 (정규화된 표기).
    pub model: String,
    /// 센서 데이터 전체 폭 (마진 포함).
    pub sensor_width: u32,
    /// 센서 데이터 전체 높이 (마진 포함).
    pub sensor_height: u32,
    /// 촬영 시 기록된 이미지 방향.
    ///
    /// 센서는 항상 같은 방향으로 읽히므로, 카메라를 세로로 들고 찍으면 데이터가 옆으로
    /// 누운 상태로 기록된다. **어느 쪽이 위쪽인지는 이 값으로만 알 수 있다.**
    ///
    /// 현상 파이프라인은 센서 좌표계에서 동작하고 방향은 결과 픽셀에 적용한다
    /// ([`crate::orientation`] 참고).
    pub orientation: crate::orientation::Orientation,
    /// 유효 이미지 영역.
    pub active_area: ActiveArea,
    /// 컬러 필터 배열 패턴.
    pub cfa: CfaPattern,
    /// 색 채널 수. 통상 3, 흑백은 1, RGBE 센서는 4.
    pub colors: u8,
    /// 블랙 레벨.
    pub black_level: BlackLevel,
    /// 화이트 레벨 (센서 포화값).
    pub white_level: u32,
    /// 색 캘리브레이션.
    pub color: ColorCalibration,
    /// 임베디드 썸네일 정보. 없으면 `None`.
    pub thumbnail: Option<ThumbnailInfo>,
}

impl RawMetadata {
    /// 유효 영역의 총 픽셀 수를 반환한다.
    ///
    /// `u64`로 계산하는 이유는 향후 파노라마 합성 결과처럼 `u32` 곱셈이 넘칠 수 있는
    /// 데이터를 같은 모델로 다룰 가능성 때문이다.
    pub fn active_pixel_count(&self) -> u64 {
        u64::from(self.active_area.width) * u64::from(self.active_area.height)
    }

    /// 유효 영역을 메가픽셀 단위로 반환한다. 로그와 진단 출력용이다.
    pub fn megapixels(&self) -> f64 {
        self.active_pixel_count() as f64 / 1_000_000.0
    }
}

/// 디코더가 추출한 센서 프레임 한 장.
///
/// `data`에 담기는 값은 아직 현상되지 않은 CFA 배열 그대로의 센서값이다.
/// 데모자이킹·톤매핑은 전량 GPU 파이프라인이 담당하며, 디코더의 현상 기능(예:
/// LibRaw의 `dcraw_process()`)은 사용하지 않는다(project.md §5).
#[derive(Debug, Clone, PartialEq)]
pub struct RawFrame {
    /// 메타데이터와 캘리브레이션.
    pub metadata: RawMetadata,
    /// 센서 값. 길이는 `stride * sensor_height`.
    data: Vec<u16>,
    /// 한 행의 요소 수. 정렬 패딩 때문에 `sensor_width * channels`보다 클 수 있다.
    stride: u32,
    /// 화소당 값의 개수.
    ///
    /// CFA 센서는 1이다 — 화소마다 필터 하나를 통과한 값 하나만 기록된다. 이미 색이
    /// 분리된 데이터는 3(Foveon) 또는 4(linear DNG)이며, 값이 화소 단위로
    /// 인터리브되어 있다.
    channels: u32,
}

/// [`RawFrame::new`]가 데이터를 거부하는 이유.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// 센서 치수가 0이다.
    ZeroDimensions,
    /// stride가 센서 폭보다 작다.
    StrideTooSmall,
    /// 데이터 길이가 `stride * sensor_height`와 맞지 않는다.
    DataLengthMismatch {
        /// 기대한 요소 수.
        expected: usize,
        /// 실제 요소 수.
        actual: usize,
    },
    /// 유효 영역이 센서 범위를 벗어난다.
    ActiveAreaOutOfBounds,
}

impl RawFrame {
    /// 센서 데이터로 프레임을 만든다.
    ///
    /// 여기서 검사하는 것들은 모두 "이후 계층에서 패닉이나 잘못된 이미지로 나타나는
    /// 문제"를 입구에서 잡기 위한 것이다. 손상된 파일이나 디코더 버그가 0 크기 프레임,
    /// 길이가 맞지 않는 버퍼, 센서 밖을 가리키는 크롭으로 흘러들어오는 경로를 막는다.
    pub fn new(metadata: RawMetadata, data: Vec<u16>, stride: u32) -> Result<Self, FrameError> {
        Self::new_interleaved(metadata, data, stride, 1)
    }

    /// 화소당 값이 여럿인 데이터로 프레임을 만든다.
    ///
    /// Foveon(3채널)이나 linear DNG(4채널)처럼 **이미 색이 분리된** 입력을 위한 것이다.
    /// 값은 화소 단위로 인터리브되어 있어야 한다 — `[c0,c1,c2][c0,c1,c2]...` 순서다.
    ///
    /// CFA 입력과 같은 타입으로 다루는 이유는 이후 계층이 둘을 **같은 경로로 옮기고**
    /// 데모자이킹 단계에서만 갈라지기 때문이다. 타입을 나누면 업로드·타일링·메타데이터
    /// 처리가 전부 두 벌이 된다.
    pub fn new_interleaved(
        metadata: RawMetadata,
        data: Vec<u16>,
        stride: u32,
        channels: u32,
    ) -> Result<Self, FrameError> {
        if metadata.sensor_width == 0 || metadata.sensor_height == 0 {
            return Err(FrameError::ZeroDimensions);
        }
        if channels == 0 {
            return Err(FrameError::ZeroDimensions);
        }
        // 한 행에는 화소마다 `channels`개의 값이 있어야 한다.
        if stride < metadata.sensor_width.saturating_mul(channels) {
            return Err(FrameError::StrideTooSmall);
        }

        let expected = stride as usize * metadata.sensor_height as usize;
        if data.len() != expected {
            return Err(FrameError::DataLengthMismatch {
                expected,
                actual: data.len(),
            });
        }

        let a = &metadata.active_area;
        if a.width == 0
            || a.height == 0
            || a.left + a.width > metadata.sensor_width
            || a.top + a.height > metadata.sensor_height
        {
            return Err(FrameError::ActiveAreaOutOfBounds);
        }

        Ok(Self {
            metadata,
            data,
            stride,
            channels,
        })
    }

    /// 화소당 값의 개수. CFA는 1, 색 분리된 입력은 3 또는 4다.
    pub fn channels(&self) -> u32 {
        self.channels
    }

    /// 센서 값 전체를 읽기 전용으로 반환한다.
    pub fn data(&self) -> &[u16] {
        &self.data
    }

    /// 한 행의 요소 수를 반환한다.
    pub fn stride(&self) -> u32 {
        self.stride
    }

    /// 지정한 행을 반환한다. 범위를 벗어나면 `None`.
    ///
    /// 행 단위 접근을 제공하는 이유는 GPU 업로드와 타일링이 행 기준으로 이루어지기
    /// 때문이다. 호출 측이 stride 계산을 되풀이하지 않게 한다.
    ///
    /// **다채널 프레임에서는 반환된 슬라이스가 화소 단위로 인터리브되어 있다.**
    /// `x`번째 화소의 `c`번째 값은 `row[x * channels + c]`다.
    pub fn row(&self, y: u32) -> Option<&[u16]> {
        if y >= self.metadata.sensor_height {
            return None;
        }
        let start = y as usize * self.stride as usize;
        Some(&self.data[start..start + self.stride as usize])
    }

    /// 센서 데이터의 메모리 사용량을 바이트로 반환한다. 진단과 예산 관리용이다.
    pub fn byte_size(&self) -> usize {
        self.data.len() * std::mem::size_of::<u16>()
    }

    /// 소유한 센서 데이터를 꺼낸다.
    ///
    /// GPU 업로드처럼 버퍼를 그대로 넘겨야 할 때 복사를 한 번 줄인다.
    pub fn into_data(self) -> Vec<u16> {
        self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 테스트용 RGGB 베이어 패턴.
    fn rggb() -> CfaPattern {
        CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ])
    }

    /// 지정한 센서 크기의 테스트 메타데이터를 만든다.
    fn metadata(sensor_w: u32, sensor_h: u32, active_w: u32, active_h: u32) -> RawMetadata {
        RawMetadata {
            make: "TestMake".to_string(),
            model: "TestModel".to_string(),
            orientation: crate::orientation::Orientation::NORMAL,
            sensor_width: sensor_w,
            sensor_height: sensor_h,
            active_area: ActiveArea {
                left: 4,
                top: 4,
                width: active_w,
                height: active_h,
            },
            cfa: rggb(),
            colors: 3,
            black_level: BlackLevel::uniform(512, [0, 2, 2, 0]),
            white_level: 16383,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [2.1, 1.0, 1.5, 0.0],
                reference_multipliers: [2.1, 1.0, 1.5, 0.0],
                rgb_from_camera: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            },
            thumbnail: Some(ThumbnailInfo {
                width: 1616,
                height: 1080,
                byte_len: 512_000,
                format: ThumbnailFormat::Jpeg,
            }),
        }
    }

    /// 정상 데이터는 프레임으로 만들어지고 값이 보존되어야 한다.
    #[test]
    fn valid_frame_is_constructed() {
        let meta = metadata(64, 32, 56, 24);
        let stride = 68; // 패딩이 있는 경우
        let frame = RawFrame::new(meta, vec![0u16; 68 * 32], stride).expect("정상 프레임");

        assert_eq!(frame.stride(), 68);
        assert_eq!(frame.data().len(), 68 * 32);
        assert_eq!(frame.byte_size(), 68 * 32 * 2);
        assert_eq!(frame.metadata.active_pixel_count(), 56 * 24);
    }

    /// 0 크기 센서는 거부되어야 한다.
    #[test]
    fn zero_dimensions_are_rejected() {
        let meta = metadata(0, 32, 8, 8);
        assert_eq!(
            RawFrame::new(meta, vec![], 0),
            Err(FrameError::ZeroDimensions)
        );
    }

    /// stride가 센서 폭보다 작으면 거부되어야 한다.
    #[test]
    fn stride_smaller_than_width_is_rejected() {
        let meta = metadata(64, 32, 56, 24);
        assert_eq!(
            RawFrame::new(meta, vec![0u16; 60 * 32], 60),
            Err(FrameError::StrideTooSmall)
        );
    }

    /// 데이터 길이가 맞지 않으면 기대값과 실제값을 알려주며 거부해야 한다.
    #[test]
    fn data_length_mismatch_is_reported() {
        let meta = metadata(64, 32, 56, 24);
        let err = RawFrame::new(meta, vec![0u16; 100], 64).unwrap_err();
        assert_eq!(
            err,
            FrameError::DataLengthMismatch {
                expected: 64 * 32,
                actual: 100
            }
        );
    }

    /// 유효 영역이 센서 밖으로 나가면 거부되어야 한다.
    #[test]
    fn active_area_outside_sensor_is_rejected() {
        let mut meta = metadata(64, 32, 56, 24);
        meta.active_area.width = 200; // left(4) + 200 > 64
        assert_eq!(
            RawFrame::new(meta, vec![0u16; 64 * 32], 64),
            Err(FrameError::ActiveAreaOutOfBounds)
        );
    }

    /// 행 접근이 stride를 반영해야 하고 범위를 벗어나면 None이어야 한다.
    #[test]
    fn row_access_respects_stride() {
        // 작은 센서라 기본 마진(4)이 들어가지 않도록 유효 영역을 원점에 붙인다.
        let mut meta = metadata(4, 3, 2, 2);
        meta.active_area = ActiveArea {
            left: 0,
            top: 0,
            width: 4,
            height: 3,
        };
        let data: Vec<u16> = (0..18u16).collect(); // stride 6 x height 3
        let frame = RawFrame::new(meta, data, 6).expect("정상 프레임");

        assert_eq!(frame.row(0), Some(&[0, 1, 2, 3, 4, 5][..]));
        assert_eq!(frame.row(2), Some(&[12, 13, 14, 15, 16, 17][..]));
        assert_eq!(frame.row(3), None);
    }

    /// 블랙 레벨은 전역값과 채널별 보정값의 합이어야 한다.
    #[test]
    fn black_level_combines_global_and_per_channel() {
        let black = BlackLevel::uniform(512, [0, 2, 3, 0]);
        assert_eq!(black.for_channel(0), 512);
        assert_eq!(black.for_channel(2), 515);
        // 범위를 벗어난 채널은 전역값만 반환한다.
        assert_eq!(black.for_channel(9), 512);
        // 패턴이 없으면 위치와 무관하게 같은 값이다.
        assert_eq!(black.at(0, 0, 0), 512);
        assert_eq!(black.at(7, 3, 2), 515);
    }

    /// 패턴이 있으면 위치에 따라 다른 값을 차감해야 한다.
    ///
    /// Leica SL2·DJI FC6310의 DNG가 이 형태다. 패턴을 무시하면 `global`이 0이라
    /// 차감이 전혀 일어나지 않는다.
    #[test]
    fn black_level_pattern_varies_by_position() {
        let pattern = BlackPattern::new(2, 2, vec![3198, 3193, 3193, 3198]).expect("2x2 패턴");
        let black = BlackLevel {
            global: 0,
            per_channel: [0; 4],
            pattern: Some(pattern),
        };

        assert_eq!(black.at(0, 0, 0), 3198);
        assert_eq!(black.at(0, 1, 0), 3193);
        assert_eq!(black.at(1, 0, 0), 3193);
        assert_eq!(black.at(1, 1, 0), 3198);

        // 패턴은 이미지 전체에 반복된다.
        assert_eq!(black.at(2, 2, 0), 3198);
        assert_eq!(black.at(101, 100, 0), 3193);
    }

    /// 패턴이 있을 때 채널 보정값은 그 위에 더해진다.
    #[test]
    fn black_level_pattern_adds_per_channel_offset() {
        let pattern = BlackPattern::new(2, 2, vec![500, 500, 500, 500]).expect("2x2 패턴");
        let black = BlackLevel {
            global: 0,
            per_channel: [1, 0, 0, 2],
            pattern: Some(pattern),
        };
        assert_eq!(black.at(0, 0, 0), 501);
        assert_eq!(black.at(0, 0, 3), 502);
    }

    /// 위치 정보 없이 조회하면 패턴의 평균을 기준으로 삼는다.
    #[test]
    fn black_level_for_channel_averages_pattern() {
        let pattern = BlackPattern::new(2, 2, vec![100, 200, 200, 300]).expect("2x2 패턴");
        let black = BlackLevel {
            global: 0,
            per_channel: [5, 0, 0, 0],
            pattern: Some(pattern),
        };
        // 평균 200 + 채널 보정 5
        assert_eq!(black.for_channel(0), 205);
    }

    /// 잘못된 패턴 치수는 거부되어야 한다.
    /// 촬영 시 계수가 쓸 만하면 그것을 쓴다.
    #[test]
    fn effective_multipliers_prefer_camera_values() {
        let cal = ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [2.1, 1.0, 1.5, 0.0],
            reference_multipliers: [2.5, 1.0, 1.3, 0.0],
            rgb_from_camera: [0.0; 12],
        };
        assert_eq!(cal.effective_multipliers(), [2.1, 1.0, 1.5, 0.0]);
    }

    /// 이미 WB가 적용된 픽셀은 유효/누락 촬영 계수나 기준 계수를 다시 곱하지 않는다.
    #[test]
    fn applied_white_balance_preserves_metadata_and_uses_identity() {
        for camera in [[1692.0, 1024.0, 2622.0, 1024.0], [0.0; 4]] {
            let cal = ColorCalibration {
                white_balance_applied: true,
                camera_multipliers: camera,
                reference_multipliers: [2.4, 1.0, 1.3, 0.0],
                rgb_from_camera: [0.0; 12],
            };
            assert_eq!(cal.effective_multipliers(), [1.0; 4]);
            assert_eq!(cal.camera_multipliers, camera);
            let unapplied = ColorCalibration {
                white_balance_applied: false,
                ..cal
            };
            assert_eq!(
                unapplied.effective_multipliers(),
                if camera[0] > 0.0 {
                    camera
                } else {
                    cal.reference_multipliers
                }
            );
        }
    }

    /// 촬영 시 계수가 비어 있으면 기준 계수로 넘어가야 한다.
    ///
    /// **중성(모두 1)으로 되돌리면 안 된다.** 채널별 감도가 크게 다른 센서에서는
    /// 중성 승수가 곧 잘못된 색이다. Sigma SD1 Merrill의 X3F가 실측 사례이며,
    /// 중성으로 두었을 때 적색이 음수로 떨어져 평균 2.9(8비트)까지 죽었다.
    #[test]
    fn effective_multipliers_fall_back_to_reference() {
        let cal = ColorCalibration {
            // LibRaw가 이 파일에서 실제로 보고한 값이다.
            white_balance_applied: false,
            camera_multipliers: [0.0, 1.0, 0.0, 0.0],
            reference_multipliers: [3.8470, 1.7755, 1.0267, 0.0],
            rgb_from_camera: [0.0; 12],
        };
        assert!(!cal.has_usable_multipliers());
        assert!(cal.has_usable_reference());
        assert_eq!(cal.effective_multipliers(), [3.8470, 1.7755, 1.0267, 0.0]);
    }

    /// 둘 다 없으면 중성으로 간다. 그것이 마지막 수단이다.
    #[test]
    fn effective_multipliers_end_at_neutral() {
        let cal = ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [0.0; 4],
            reference_multipliers: [f32::NAN, 1.0, 1.0, 0.0],
            rgb_from_camera: [0.0; 12],
        };
        assert_eq!(cal.effective_multipliers(), [1.0; 4]);
    }

    /// 음수나 NaN이 섞인 계수는 쓸 수 없다고 판정해야 한다.
    #[test]
    fn multipliers_with_bad_values_are_rejected() {
        let bad = |m: [f32; 4]| ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: m,
            reference_multipliers: [1.0; 4],
            rgb_from_camera: [0.0; 12],
        };
        assert!(!bad([-1.0, 1.0, 1.0, 0.0]).has_usable_multipliers());
        assert!(!bad([f32::NAN, 1.0, 1.0, 0.0]).has_usable_multipliers());
        assert!(!bad([f32::INFINITY, 1.0, 1.0, 0.0]).has_usable_multipliers());
        // 4번째 채널은 판정에 넣지 않는다 — 3채널 센서에서 항상 0이다.
        assert!(bad([2.0, 1.0, 1.5, 0.0]).has_usable_multipliers());
    }

    /// 값이 모두 같은 패턴은 균일하다고 판정해야 한다.
    ///
    /// 실측에서 Leica SL2가 2x2 네 칸 모두 511, Fujifilm X-T50이 6x6 서른여섯 칸
    /// 모두 1020이었다. 두 경우 모두 위치별 조회가 필요 없다.
    #[test]
    fn uniform_pattern_is_detected() {
        let leica = BlackPattern::new(2, 2, vec![511, 511, 511, 511]).expect("2x2");
        assert_eq!(leica.uniform_value(), Some(511));

        let fuji = BlackPattern::new(6, 6, vec![1020; 36]).expect("6x6");
        assert_eq!(fuji.uniform_value(), Some(1020));
    }

    /// 한 칸이라도 다르면 균일하지 않다.
    ///
    /// DJI FC6310이 실제로 이 경우다 — [3198, 3193, 3193, 3198]. 차이가 5뿐이지만
    /// 실제 데이터이므로 버려서는 안 된다.
    #[test]
    fn varying_pattern_is_not_uniform() {
        let dji = BlackPattern::new(2, 2, vec![3198, 3193, 3193, 3198]).expect("2x2");
        assert_eq!(dji.uniform_value(), None);
    }

    /// 균일 판정은 `global`이 아니라 **패턴 값**을 돌려주어야 한다.
    ///
    /// 패턴을 담은 파일은 `global`이 0인 경우가 많다. `global`로 대체하면 차감이
    /// 사라져 검은 부분이 들린다 — 오류 없이 그림만 틀리는 종류의 결함이다.
    #[test]
    fn uniform_base_uses_pattern_value_not_global() {
        let level = BlackLevel {
            global: 0,
            per_channel: [0; 4],
            pattern: BlackPattern::new(2, 2, vec![511, 511, 511, 511]),
        };
        assert_eq!(
            level.uniform_base(),
            Some(511),
            "global 0이 아니라 511이어야 한다"
        );
    }

    /// 패턴이 없으면 `global`이 기준값이다.
    #[test]
    fn uniform_base_falls_back_to_global_without_pattern() {
        let level = BlackLevel::uniform(1008, [0; 4]);
        assert_eq!(level.uniform_base(), Some(1008));
    }

    /// 값이 다른 패턴에는 단일 기준값이 없다.
    #[test]
    fn uniform_base_is_none_for_varying_pattern() {
        let level = BlackLevel {
            global: 0,
            per_channel: [0; 4],
            pattern: BlackPattern::new(2, 2, vec![3198, 3193, 3193, 3198]),
        };
        assert_eq!(level.uniform_base(), None);
    }

    #[test]
    fn invalid_black_pattern_is_rejected() {
        assert!(BlackPattern::new(0, 2, vec![]).is_none());
        assert!(BlackPattern::new(2, 0, vec![]).is_none());
        // 값 개수가 치수와 맞지 않는다.
        assert!(BlackPattern::new(2, 2, vec![1, 2, 3]).is_none());
    }

    /// 화이트밸런스 계수 유효성 판단이 0과 NaN을 걸러내야 한다.
    #[test]
    fn wb_multiplier_validity_is_checked() {
        let mut color = ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [2.0, 1.0, 1.5, 0.0],
            reference_multipliers: [2.0, 1.0, 1.5, 0.0],
            rgb_from_camera: [0.0; 12],
        };
        assert!(color.has_usable_multipliers());

        // RGB 중 하나가 0이면 쓸 수 없다.
        color.camera_multipliers[1] = 0.0;
        assert!(!color.has_usable_multipliers());

        color.camera_multipliers = [2.0, f32::NAN, 1.5, 0.0];
        assert!(!color.has_usable_multipliers());
    }

    /// JPEG 썸네일만 그리드에서 곧바로 쓸 수 있어야 한다.
    #[test]
    fn adequacy_requires_both_usability_and_size() {
        let big = ThumbnailInfo {
            width: 1620,
            height: 1080,
            byte_len: 500_000,
            format: ThumbnailFormat::Jpeg,
        };
        let small = ThumbnailInfo {
            width: 160,
            height: 120,
            byte_len: 13_000,
            format: ThumbnailFormat::Jpeg,
        };
        let big_but_unusable = ThumbnailInfo {
            width: 1620,
            height: 1080,
            byte_len: 500_000,
            format: ThumbnailFormat::H265,
        };

        assert!(big.is_adequate_for_width(1600));
        assert!(
            !small.is_adequate_for_width(1600),
            "160px를 1600px로 늘리는 것은 10배다"
        );
        assert!(
            !big_but_unusable.is_adequate_for_width(1600),
            "그릴 수 없으면 크기와 무관하게 쓸 수 없다"
        );

        // 목표의 절반이 경계다. 2배 확대가 실용적 상한이라는 판단이다.
        assert!(big.is_adequate_for_width(3240), "정확히 2배는 허용");
        assert!(!big.is_adequate_for_width(3241), "2배를 넘으면 거부");
    }

    #[test]
    fn only_jpeg_thumbnails_are_grid_usable() {
        let jpeg = ThumbnailInfo {
            width: 1620,
            height: 1080,
            byte_len: 424_040,
            format: ThumbnailFormat::Jpeg,
        };
        assert!(jpeg.is_usable_for_grid());

        // 최신 Canon CR3처럼 H.265 프리뷰인 경우 그리드가 쓸 수 없다.
        let h265 = ThumbnailInfo {
            format: ThumbnailFormat::H265,
            ..jpeg
        };
        assert!(!h265.is_usable_for_grid());

        // 형식이 JPEG이어도 데이터가 비어 있으면 쓸 수 없다.
        let empty = ThumbnailInfo {
            byte_len: 0,
            ..jpeg
        };
        assert!(!empty.is_usable_for_grid());
    }

    /// 데모자이킹 필요 여부가 패턴별로 올바르게 판단되어야 한다.
    #[test]
    fn demosaic_need_depends_on_pattern() {
        assert!(rggb().needs_demosaic());
        assert!(CfaPattern::XTrans([CfaColor::Green; 36]).needs_demosaic());
        assert!(!CfaPattern::Monochrome.needs_demosaic());
        assert!(!CfaPattern::NoCfa.needs_demosaic());
    }

    /// 다채널 프레임은 화소당 값 개수를 보고해야 한다.
    #[test]
    fn interleaved_frame_reports_channels() {
        // 센서 16x8, 유효 영역 4x2. 헬퍼가 유효 영역을 (4,4)에 두므로 센서가 더 커야 한다.
        let meta = metadata(16, 8, 4, 2);
        // 폭 16 × 3채널 = 48이 한 행이고, 높이가 8이다.
        let frame =
            RawFrame::new_interleaved(meta, vec![7u16; 48 * 8], 48, 3).expect("3채널 프레임");
        assert_eq!(frame.channels(), 3);
        assert_eq!(frame.stride(), 48);
        assert_eq!(frame.row(0).expect("행").len(), 48);
    }

    /// 기본 생성자는 단일 채널이다.
    #[test]
    fn plain_frame_is_single_channel() {
        let meta = metadata(16, 8, 4, 2);
        let frame = RawFrame::new(meta, vec![7u16; 16 * 8], 16).expect("단일 채널 프레임");
        assert_eq!(frame.channels(), 1);
    }

    /// stride가 `폭 × 채널 수`보다 작으면 거부해야 한다.
    ///
    /// 단일 채널 기준으로만 검사하면 3채널 데이터에서 행이 겹쳐 읽혀 이미지가
    /// 기울어진다. 오류가 아니라 조용히 틀리는 종류다.
    #[test]
    fn stride_must_cover_all_channels() {
        let meta = metadata(16, 8, 4, 2);
        // 폭 16 × 3채널 = 48이 필요한데 16만 준다.
        assert_eq!(
            RawFrame::new_interleaved(meta, vec![0u16; 16 * 8], 16, 3),
            Err(FrameError::StrideTooSmall)
        );
    }

    /// 채널 수 0은 거부해야 한다.
    #[test]
    fn zero_channels_is_rejected() {
        let meta = metadata(16, 8, 4, 2);
        assert_eq!(
            RawFrame::new_interleaved(meta, vec![0u16; 16 * 8], 16, 0),
            Err(FrameError::ZeroDimensions)
        );
    }
}
