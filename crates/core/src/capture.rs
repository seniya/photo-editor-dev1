//! 촬영 정보. 카메라의 현지 시각과 알려진 오프셋을 OS 시간대로 변환하지 않는다.

/// 원문과 검증된 검색 값을 함께 보관하는 촬영 시각.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureTime {
    /// EXIF DateTimeOriginal 원문. 없으면 None, 빈칸 미상 표기는 Some으로 보존한다.
    pub original: Option<String>,
    /// EXIF OffsetTimeOriginal 원문. 알려지지 않은 오프셋을 UTC로 만들지 않는다.
    pub offset_original: Option<String>,
    /// 검증된 현지 시각 YYYY-MM-DDTHH:MM:SS. UTC가 아니다.
    pub local: Option<String>,
    /// 유효한 원문 오프셋의 분 단위 값.
    pub offset_minutes: Option<i16>,
    /// 디코더가 관측한 원문 읽기/중복 오류 비트.
    pub source_flags: u32,
    /// 누락/미상과 구별하는 잘못된 시각·오프셋·원문 읽기 오류.
    pub errors: Vec<String>,
}
impl CaptureTime {
    /// EXIF 원문을 순수 계산으로 검증한다. 시스템 TZ·mktime·파일 수정일은 사용하지 않는다.
    pub fn from_exif(original: Option<&str>, offset: Option<&str>, source_flags: u32) -> Self {
        let mut time = Self {
            original: original.map(str::to_owned),
            offset_original: offset.map(str::to_owned),
            source_flags,
            ..Default::default()
        };
        if source_flags & (4 | 16) != 0 {
            time.errors.push("촬영시각 태그 읽기/중복 오류".into());
        } else if let Some(raw) = original
            && !unknown(raw)
        {
            match local_time(raw) {
                Some(local) => time.local = Some(local),
                None => time.errors.push("유효하지 않은 EXIF 촬영시각".into()),
            }
        }
        if source_flags & (8 | 32) != 0 {
            time.errors.push("촬영 오프셋 태그 읽기/중복 오류".into());
        } else if let Some(raw) = offset
            && !unknown(raw)
        {
            match offset_minutes(raw) {
                Some(minutes) => time.offset_minutes = Some(minutes),
                None => time.errors.push("유효하지 않은 EXIF 오프셋".into()),
            }
        }
        time
    }
}

/// LibRaw가 보고하는 촬영 값. 0 기본값은 미보고, 음수/비유한 값은 오류로 구분한다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureMetadata {
    /// ISO 감도. 미보고이면 None.
    pub iso: Option<f32>,
    /// 셔터 노출 시간(초).
    pub exposure_seconds: Option<f32>,
    /// 조리개 f-number.
    pub aperture: Option<f32>,
    /// 초점거리(mm).
    pub focal_length_mm: Option<f32>,
    /// 보고된 렌즈 이름. 미보고이면 None.
    pub lens: Option<String>,
    /// 원문 촬영시각과 오프셋.
    pub time: CaptureTime,
    /// 숫자 필드의 잘못된 값 등 추출 진단.
    pub errors: Vec<String>,
}
impl CaptureMetadata {
    /// 보고된 값을 단위가 명확한 중립 모델로 옮긴다. 누락을 가짜 숫자로 채우지 않는다.
    pub fn from_reported(values: [f32; 4], lens: &str, time: CaptureTime) -> Self {
        let mut errors = Vec::new();
        let mut checked = [None; 4];
        for (index, (name, value)) in ["ISO", "셔터", "조리개", "초점거리"]
            .iter()
            .zip(values)
            .enumerate()
        {
            if value.is_finite() && value > 0.0 {
                checked[index] = Some(value);
            } else if value != 0.0 {
                errors.push(format!("{name}: 잘못된 값 {value}"));
            }
        }
        let lens = lens.trim();
        Self {
            iso: checked[0],
            exposure_seconds: checked[1],
            aperture: checked[2],
            focal_length_mm: checked[3],
            lens: (!lens.is_empty()).then(|| lens.to_string()),
            time,
            errors,
        }
    }
}

/// EXIF가 정의하는 빈칸 미상 표기는 오류와 구분하고 원문은 유지한다.
fn unknown(raw: &str) -> bool {
    raw.bytes().all(|byte| byte == b' ' || byte == b':')
}

/// 고정 위치의 ASCII 십진수를 읽는다. 유니코드 숫자나 부호는 허용하지 않는다.
fn digits(bytes: &[u8]) -> Option<u32> {
    bytes.iter().try_fold(0, |value, byte| {
        byte.is_ascii_digit()
            .then(|| value * 10 + u32::from(byte - b'0'))
    })
}

/// Gregorian 날짜의 윤년·월 말과 시분초를 검증한다.
fn local_time(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    if bytes.len() != 19
        || bytes[4] != b':'
        || bytes[7] != b':'
        || bytes[10] != b' '
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let (year, month, day, hour, minute, second) = (
        digits(&bytes[0..4])?,
        digits(&bytes[5..7])?,
        digits(&bytes[8..10])?,
        digits(&bytes[11..13])?,
        digits(&bytes[14..16])?,
        digits(&bytes[17..19])?,
    );
    if year == 0 || !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day == 0 || day > days {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
    ))
}

/// ±HH:MM을 분으로 읽고 미상 오프셋과 실제 +00:00을 구별한다.
fn offset_minutes(raw: &str) -> Option<i16> {
    let bytes = raw.as_bytes();
    if bytes.len() != 6 || !matches!(bytes[0], b'+' | b'-') || bytes[3] != b':' {
        return None;
    }
    let (hour, minute) = (digits(&bytes[1..3])?, digits(&bytes[4..6])?);
    if hour > 23 || minute > 59 {
        return None;
    }
    let value = (hour * 60 + minute) as i16;
    Some(if bytes[0] == b'-' { -value } else { value })
}

/// UI/DB 날짜 범위의 ISO 날짜를 검증한다. 실제 시각 변환은 수행하지 않는다.
pub fn valid_date(date: &str) -> bool {
    if date.len() != 10 || date.as_bytes()[4] != b'-' || date.as_bytes()[7] != b'-' {
        return false;
    }
    local_time(&format!("{} 00:00:00", date.replace('-', ":"))).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 오프셋 미상은 UTC가 아니며 원문과 촬영 지역 시각을 그대로 보존한다.
    #[test]
    fn local_time_preserves_unknown_and_known_offsets() {
        let raw = "2026:09:05 21:30:45";
        let unknown = CaptureTime::from_exif(Some(raw), None, 1);
        assert_eq!(unknown.original.as_deref(), Some(raw));
        assert_eq!(unknown.local.as_deref(), Some("2026-09-05T21:30:45"));
        assert_eq!(unknown.offset_minutes, None);
        for (text, minutes) in [("+09:00", 540), ("-03:30", -210), ("+00:00", 0)] {
            let time = CaptureTime::from_exif(Some(raw), Some(text), 3);
            assert_eq!(time.local, unknown.local);
            assert_eq!(time.offset_minutes, Some(minutes));
            assert_eq!(time.offset_original.as_deref(), Some(text));
        }
    }

    /// 부재·표준의 빈칸 미상·잘못된 값·중복 원문을 서로 구별한다.
    #[test]
    fn absent_unknown_invalid_and_conflicting_times_are_distinct() {
        assert_eq!(
            CaptureTime::from_exif(None, None, 0),
            CaptureTime::default()
        );
        let blank = CaptureTime::from_exif(Some("    :  :     :  :  "), Some("   :  "), 3);
        assert!(blank.local.is_none() && blank.offset_minutes.is_none() && blank.errors.is_empty());
        assert!(blank.original.is_some());
        for date in [
            "2025:02:29 12:00:00",
            "1900:02:29 12:00:00",
            "2026:04:31 00:00:00",
            "2026:09:05 24:00:00",
            "2026:09:05 10:20:60",
        ] {
            let time = CaptureTime::from_exif(Some(date), None, 1);
            assert!(time.local.is_none() && !time.errors.is_empty());
        }
        assert!(
            CaptureTime::from_exif(Some("2000:02:29 12:00:00"), None, 1)
                .local
                .is_some()
        );
        let invalid = CaptureTime::from_exif(Some("2026:09:05 12:00:00"), Some("+24:00"), 3);
        assert!(
            invalid.local.is_some()
                && invalid.offset_minutes.is_none()
                && !invalid.errors.is_empty()
        );
        assert!(
            CaptureTime::from_exif(Some("2026:09:05 12:00:00"), None, 1 | 16)
                .local
                .is_none()
        );
    }

    /// LibRaw의 미보고 0과 음수/비유한 오류를 구별한다.
    #[test]
    fn missing_capture_numbers_are_not_fake_zero_measurements() {
        let metadata =
            CaptureMetadata::from_reported([0.0, -1.0, f32::NAN, 50.0], "", CaptureTime::default());
        assert_eq!(metadata.iso, None);
        assert_eq!(metadata.exposure_seconds, None);
        assert_eq!(metadata.aperture, None);
        assert_eq!(metadata.focal_length_mm, Some(50.0));
        assert_eq!(metadata.lens, None);
        assert_eq!(metadata.errors.len(), 2);
        assert!(valid_date("2024-02-29"));
        assert!(!valid_date("2025-02-29"));
        assert!(!valid_date("2024-2-29"));
    }
}
