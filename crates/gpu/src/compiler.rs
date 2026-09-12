//! Windows Dx12 컴파일러 선택. 버전 고정 DXC는 실행 파일 기준으로만 찾는다.
use std::path::Path;

/// 공식 DXC 1.8.2505.1 설치 도구와 공유하는 실행 파일 상대 경로.
pub const DXC_DIRECTORY: &str = "gpu-runtime/dxc-1.8.2505.1";

/// 환경 변수의 명시적 FXC/DXC 선택을 우선하고 설치된 DXC를 기본으로 사용한다.
/// Linux에서도 정책을 검사할 수 있도록 OS와 환경을 인자로 받는다.
pub(super) fn configure(
    descriptor: &mut wgpu::InstanceDescriptor,
    windows: bool,
    requested: Option<&str>,
    executable: &Path,
) -> Result<(), String> {
    if !windows || !descriptor.backends.contains(wgpu::Backends::DX12) {
        return Ok(());
    }
    let mode = requested.map(str::to_ascii_lowercase);
    match mode.as_deref() {
        Some("fxc") => {
            descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
            return Ok(());
        }
        None | Some("dxc" | "dynamicdxc") => {}
        Some(_) => return Err("WGPU_DX12_COMPILER는 fxc 또는 dxc를 사용하세요. 이 빌드는 static DXC를 포함하지 않습니다.".into()),
    }
    let directory = executable
        .parent()
        .unwrap_or(Path::new("."))
        .join(DXC_DIRECTORY);
    let compiler = directory.join("dxcompiler.dll");
    let validator = directory.join("dxil.dll");
    if compiler.is_file() && validator.is_file() {
        let path = compiler
            .to_str()
            .ok_or("DXC 경로를 UTF-8로 표현할 수 없습니다.")?;
        descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::DynamicDxc {
            dxc_path: path.to_owned(),
            max_shader_model: wgpu::DxcShaderModel::V6_7,
        };
    } else if requested.is_some() || compiler.exists() || validator.exists() {
        return Err("고정 DXC 런타임이 없습니다. python scripts/fetch-dxc.py를 실행하거나 WGPU_DX12_COMPILER=fxc로 비교하세요.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 전역 환경을 바꾸지 않고 DXC 설치·명시 FXC·누락과 비Windows 경로를 검사한다.
    #[test]
    fn selection_is_explicit_and_relative_to_executable() {
        let root = std::env::temp_dir().join(format!("photo-dxc-policy-{}", std::process::id()));
        let directory = root.join(DXC_DIRECTORY);
        std::fs::create_dir_all(&directory).unwrap();
        let executable = root.join("studio.exe");
        let mut descriptor = wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        };
        assert!(configure(&mut descriptor, true, Some("dxc"), &executable).is_err());
        std::fs::write(directory.join("dxcompiler.dll"), b"fixture").unwrap();
        assert!(configure(&mut descriptor, true, None, &executable).is_err());
        std::fs::write(directory.join("dxil.dll"), b"fixture").unwrap();
        configure(&mut descriptor, true, None, &executable).unwrap();
        assert!(
            matches!(&descriptor.backend_options.dx12.shader_compiler, wgpu::Dx12Compiler::DynamicDxc { dxc_path, .. } if Path::new(dxc_path) == directory.join("dxcompiler.dll"))
        );
        configure(&mut descriptor, true, Some("FXC"), &executable).unwrap();
        assert!(matches!(
            descriptor.backend_options.dx12.shader_compiler,
            wgpu::Dx12Compiler::Fxc
        ));
        assert!(configure(&mut descriptor, true, Some("staticdxc"), &executable).is_err());
        configure(&mut descriptor, false, Some("invalid"), &executable).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
