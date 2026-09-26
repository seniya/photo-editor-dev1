use std::io::Cursor;

use winit::window::Icon;

/// 원본 아이콘에서 만든 256px PNG를 실행 파일에 포함해 창 아이콘으로 읽는다.
pub fn window_icon() -> Result<Icon, String> {
    let png = include_bytes!("../../../assets/icon/icon-window.png");
    let decoder = png::Decoder::new(Cursor::new(png));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("아이콘 PNG: {e}"))?;
    let mut rgba = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or("아이콘 크기가 너무 큽니다")?
    ];
    let info = reader
        .next_frame(&mut rgba)
        .map_err(|e| format!("아이콘 PNG: {e}"))?;
    Icon::from_rgba(rgba[..info.buffer_size()].to_vec(), info.width, info.height)
        .map_err(|e| format!("창 아이콘: {e}"))
}

#[cfg(test)]
mod tests {
    /// 내장 PNG가 창 아이콘 규격에 맞게 해독되는지 검사한다.
    #[test]
    fn bundled_icon_decodes() {
        assert!(super::window_icon().is_ok());
    }
}
