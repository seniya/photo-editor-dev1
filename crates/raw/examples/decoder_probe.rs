//! 113 후보 비교용: 원시 센서 전체를 little-endian u16으로 stdout에 기록한다.
//! 메타데이터/언팩 시간은 stderr다. 표시 픽셀이나 캘리브레이션 적용 결과가 아니다.
use photo_raw::{BuildInfo, LibRawFile, RawDecoder};
use std::{
    io::{self, Write},
    path::Path,
    time::Instant,
};

/// 센서 값을 플랫폼 바이트 순서와 무관한 u16 LE로 스트림에 기록한다.
fn write_pixels(mut output: impl Write, pixels: &[u16]) -> io::Result<()> {
    for &pixel in pixels {
        output.write_all(&pixel.to_le_bytes())?;
    }
    output.flush()
}

/// 원본 하나를 현재 계약으로 언팩하고 메타데이터와 비교 가능한 센서 바이트를 분리한다.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("RAW path required")?;
    let start = Instant::now();
    let mut decoder = LibRawFile::open(Path::new(&path))?;
    let frame = decoder.unpack()?;
    eprintln!(
        "backend={:?} unpack_ms={:.3} stride={} channels={} metadata={:#?}",
        BuildInfo::query(),
        start.elapsed().as_secs_f64() * 1000.,
        frame.stride(),
        frame.channels(),
        frame.metadata
    );
    write_pixels(io::BufWriter::new(io::stdout().lock()), frame.data())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 알려진 16비트 패턴의 바이트 순서/길이를 검증한다.
    #[test]
    fn sensor_output_is_little_endian() {
        let mut output = Vec::new();
        write_pixels(&mut output, &[0, 1, 0x1234, 0xffff]).unwrap();
        assert_eq!(output, [0, 0, 1, 0, 0x34, 0x12, 0xff, 0xff]);
    }
}
