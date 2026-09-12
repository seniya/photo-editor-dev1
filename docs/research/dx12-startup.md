# RTX 5080 / Dx12 시작 정지 조사

2026-09-12 · [Windows 절차](../guides/dx12-startup.md) · [ADR-0063](../adr/ADR-0063-Dx12-DXC-비교와-단계별-시작-진단.md)

## 확인된 사실과 가설

- 오너 396ac37 실행본은 GPU 이름/Dx12 요약 뒤 정지, 같은 실행본 Vulkan은 정상 사용·재실행.
- 32에서 셰이더를 분리했고 34에서 미리보기 계산을 작업자로 분리했다. 이후 Dx12 단계별
  결과는 아직 없으므로 구버전 증상을 현재 특정 함수 정지로 단정하지 않는다.
- 현재 잠금 버전 wgpu27.0.1/wgpu-types27.0.1의 `Dx12Compiler::default()`는 FXC다.
  `InstanceDescriptor::from_env_or_default()`가 `WGPU_DX12_COMPILER`를 읽는다.
  wgpu-hal27.0.4는 선택한 컴파일러 로딩 실패를 오류로 반환한다.
- [wgpu #7443](https://github.com/gfx-rs/wgpu/issues/7443)은 Dx12/FXC 과다 컴파일 지연 사례다.
  이 근거로 FXC 경로를 우선 비교하되 RTX5080 장애 원인으로 확정하지 않는다.
  [해당 버전 원문](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu-types/src/instance.rs)과
  로컬 Cargo registry 소스를 대조했다. 최신 문서의 옵션 이름/기본값을 섞지 않았다.

## 수정·진단 범위

1. 고정 DXC 설치 후 Windows Dx12가 동적 DXC를 선택. 명시 FXC로 같은 코드 비교 가능.
2. 실행 파일 상대의 고정 디렉터리를 절대 경로로 전달. 기본 DLL 검색 경로에 의존하지 않음.
3. 누락/불완전 런타임·잘못된 컴파일러 설정에 설명 있는 오류. 자동 Vulkan 전환 없음.
4. 드라이버/컴파일러와 인스턴스→장치→컴파일→큐→서피스→첫 present 로그.
5. 중립·디테일·float 합성 센서 현상/readback 검사, BGRA 표시/egui 셰이더 컴파일 검사.
6. 최대90초의 진단 자식 FXC/DXC 비교, timeout과 실제 종료 코드 분리·새 임시 로그 폴더.

공식 [DXC1.8.2505.1](https://github.com/microsoft/DirectXShaderCompiler/releases/tag/v1.8.2505.1)
`dxc_2025_07_14.zip`은 SHA-256
`9ad895a6b039e3a8f8c22a1009f866800b840a74b50db9218d13319e215ea8a4`다.
GitHub 공식 API asset digest와 Linux에서 다운로드한 26,505,604바이트 ZIP의 직접 해시가
일치한다. `bin/x64/dxcompiler.dll`, `dxil.dll`, LICENSE-LLVM/MIT/MS 및 릴리스 노트를
확인했다. 최소 DXC1.8.2502 요구를 만족하는 고정 후보이며 최신 버전이라는 주장은 아니다.

## Linux 검사와 남은 판정

전체 workspace 기본571/LibRaw643 pass(20.22/56.68초, 빌드 포함). 컴파일러 정책을 OS/환경
인자로 분리해 설치·강제 FXC·누락·비Windows를 검사했다. 실제 Vulkan에서 새 GPU 진단의
정상 픽셀·float 유한값을 검증했다. 설치/시간제한 Python3검사3개와 실제 공식 ZIP 설치를
확인했다. Windows DLL을 Linux에서 실행하지 않았다.

첫 진단 모듈 삽입이 기존 cfg(test)에 붙어 빌드 실패해 모듈 선언을 수정했다. 고정4바이트
묶음의 clippy 경고2개는 as_chunks로 수정하고 관련 실제 GPU 검사를 다시 수행해 통과했다.
정적/릴리스 최종 결과·시간은 [이번 state](../state/20260912_170100.md)에 기록한다. 릴리스 Vulkan 진단은0.25초에 정상 완료했다. 원본/편집 산술·DB 형식·UI 배치를
바꾸지 않아 새 화면8장 캡처는 생략한다. 실제 창 시작은 오너 단계별 로그로 확인한다.

해결 판정에는 오너 DXC 진단 완료와 실제 창/ARW 보정·저장·출력·종료/재실행 결과가 필요하다.
FXC/DXC 모두 실패하면 마지막 단계로 다음 변경을 결정한다. 레지스트리/TDR 시간이나
드라이버를 임의 변경하지 않으며 영구 GPU 정지를 앱 스레드에서 강제로 복구하지 않는다.

현재 DXC 설치는 소스 빌드 오너 사용용이다. 정식 패키징의 DLL 포함/서명/고지 이동 자동화는
Windows 비교로 선택이 확정된 뒤 진행한다. 동적 DXC를 포함하지 않은 기존 배포 도구는
여전히 기존 FXC 경로를 사용한다. static-dxc와 전체 셰이더 재작성도 결과 전 보류한다.

## 오너 비교 결과와 label 수정 (2026-09-12 후속)

실행본c70098e2cdc0·Windows x64/LibRaw·RTX5080·Dx12·드라이버32.0.16.1047.
오너가 fxc.log와 dxc.log를 직접 제공했다. summary.json/실제 창 로그는 아직 없다.

| 항목 | FXC | DXC |
|---|---:|---:|
| 중립 컴파일 | 9.693초 | 3.461초 |
| 원본 선형 컴파일 | 5.277초 | `error reading '원본 선형'` 실패 |
| float 중립 컴파일 | 9.509초 | 미도달 |
| 중립/디테일/float 실행·읽기 | 모두 완료 | 미도달 |
| BGRA 두 형식 사진/UI 컴파일 | 모두 완료 | 미도달 |

현재 FXC는 전체 헤드리스 진단을 완료했다. 예전396ac37의 창 시작 정지를 현재 버전의
지속 정지로 해석하지 않는다. 다만 FXC 초기 컴파일 지연은 여전히 크다. DXC 실패는
설치/장치 선택/중립 컴파일 이후이며 단순 DLL 누락이나 GPU 미지원 증거가 아니다.

wgpu-hal27.0.4의 dx12/device.rs가 모듈 label을 raw_name에 저장하고 shader_compilation.rs의
compile_dxc가 이를 source_name 첫 인자로 전달한다. [wgpu5659](https://github.com/gfx-rs/wgpu/issues/5659)에도
모듈 label이 파일처럼 해석되는 같은 오류 유형이 있다. 문자 인코딩만이 원인인지까지는
확정하지 않는다. 영어 이름으로 치환하기보다 네 디테일 ShaderModuleDescriptor의 label을
None으로 만들어 불필요한 파일 인자를 없앤다. 파이프라인/로그의 한글 단계명은 유지한다.
생성 WGSL·셰이더 산술·리소스/저장 계약은 그대로다.

새 회귀는 네 단계/두 형식 모두 label 없음과 기존 WGSL 동일을 확인한다. 실제 Vulkan
GPU 전체검사와 Studio 합성 진단으로 컴파일/실행을 검증하며 Windows DXC 재확인이 남는다.
이 수정으로 예전 시작 장애 전체가 해결됐다고 단정하지 않는다.

## 수정 후 Windows DXC 통과 (2026-09-12)

오너 제공 실행본4ddef5e28019/windows-x86_64/libraw=true, RTX5080/Dx12/드라이버32.0.16.1047,
DynamicDxc1.8.2505.1/V6_7에서 전체 진단 완료. 중립2.172초, 디테일2.411초(원본 선형2.260초),
float 중립3.297초/디테일0.070초, 중립·디테일·float 실행/readback 각0.008/0.004/0.001초다.
BGRA 두 형식의 사진/egui 셰이더도 모두 완료했다. 모듈 이름 읽기 오류는 수정 후 해소됐다.

캐시/실행 순서를 통제하지 않아 과거 FXC와 엄밀한 속도 배율을 계산하지 않는다. 진단이
포함하지 않는 실제 서피스/첫 present와 ARW 편집·저장·출력·종료/재실행은 별도 오너 확인이
필요하다. 새 코드 변경 없이 기존 실행본으로 실제 창을 확인한다.

2026-09-12 오너 후속: 4ddef5e 실행본의 Dx12/DXC 창 실행 안내에 “잘열린다!!”고
응답했다. 보고된 창 시작 정지는 이 경로에서 해소 확인으로 갱신한다. 원래 장애의
내부 원인 확정·FXC 실제 창·ARW 보정/저장/출력·정상 종료/재실행 통과로 확대하지 않는다.
