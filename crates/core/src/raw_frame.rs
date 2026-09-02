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

/// 블랙 레벨 — 센서가 빛을 받지 않았을 때의 기준값.
///
/// 이 값을 빼지 않으면 검은 부분이 들리고 대비가 잘못 계산된다. 전역 값과 채널별
/// 보정값이 함께 제공되며, 실제 차감값은 둘을 합한 것이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlackLevel {
    /// 모든 채널에 공통으로 적용되는 블랙 레벨.
    pub global: u32,
    /// 채널별 추가 보정값. CFA 채널 순서와 대응한다.
    pub per_channel: [u32; 4],
}

impl BlackLevel {
    /// 지정한 채널에 실제로 차감해야 할 블랙 레벨을 반환한다.
    ///
    /// 채널 인덱스가 범위를 벗어나면 전역 값만 돌려준다 — 흑백 센서처럼 채널이
    /// 하나뿐인 경우를 호출 측에서 특별 취급하지 않아도 되게 한다.
    pub fn for_channel(&self, channel: usize) -> u32 {
        match self.per_channel.get(channel) {
            Some(extra) => self.global.saturating_add(*extra),
            None => self.global,
        }
    }
}

/// 촬영 시점의 화이트밸런스 계수와 카메라 색공간 변환 행렬.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorCalibration {
    /// 카메라가 기록한 화이트밸런스 계수 (채널별 승수).
    pub camera_multipliers: [f32; 4],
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
        // 첫 3채널(RGB)이 모두 유한하고 양수여야 쓸 수 있다.
        self.camera_multipliers[..3]
            .iter()
            .all(|m| m.is_finite() && *m > 0.0)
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
    /// 한 행의 요소 수. 정렬 패딩 때문에 `sensor_width`보다 클 수 있다.
    stride: u32,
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
        if metadata.sensor_width == 0 || metadata.sensor_height == 0 {
            return Err(FrameError::ZeroDimensions);
        }
        if stride < metadata.sensor_width {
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
        })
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
            black_level: BlackLevel {
                global: 512,
                per_channel: [0, 2, 2, 0],
            },
            white_level: 16383,
            color: ColorCalibration {
                camera_multipliers: [2.1, 1.0, 1.5, 0.0],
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
        let black = BlackLevel {
            global: 512,
            per_channel: [0, 2, 3, 0],
        };
        assert_eq!(black.for_channel(0), 512);
        assert_eq!(black.for_channel(2), 515);
        // 범위를 벗어난 채널은 전역값만 반환한다.
        assert_eq!(black.for_channel(9), 512);
    }

    /// 화이트밸런스 계수 유효성 판단이 0과 NaN을 걸러내야 한다.
    #[test]
    fn wb_multiplier_validity_is_checked() {
        let mut color = ColorCalibration {
            camera_multipliers: [2.0, 1.0, 1.5, 0.0],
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
}
