# 비동기 미리보기 — Windows 사용·확인

[34 검증](../validation/async-preview.md) · [오너 #44](../OWNER-ACTIONS.md#44-로드맵-34-windows-비동기-미리보기)

RAW 준비와 보정 계산을 별도 작업자로 옮겼다. 조작 중 이전 완성 사진을 유지하며 새 결과를
계속 표시하고, 손을 놓으면 마지막 값까지 반영한다. 저장은 현재 입력값을 사용한다.

프로그램을 정상 종료하고 프로젝트 PowerShell에서 한 줄씩 실행한다. 갱신/빌드가 실패하면
그 오류부터 확인한다.

```powershell
git pull --ff-only
cargo build --release -p studio --features libraw
$env:WGPU_BACKEND = "vulkan"
.\target\release\studio.exe --version
.\target\release\studio.exe
```

1. 소니 α7 IV ARW를 연다. 준비 중 창 이동·패널 조작이 가능한지 확인한다.
2. 노이즈·선명화·노출을 연속으로 움직인다. 숫자와 패널이 떨리지 않고 조작 중에도 사진이
   갱신되는지, 손을 놓은 뒤 마지막 숫자와 사진이 맞는지 확인한다.
3. 100% 확대 후 여러 방향으로 이동하고 사진을 빠르게 전환한다. 다른 사진이 끼어들거나
   이전 영역/타일 경계가 남지 않는지 확인한다. 준비 중 이전 완성 화면 잠깐 유지는 정상이다.
4. 보정 직후 저장·undo·출력하고 종료/재실행한다. 마지막 편집값과 JPEG/PNG/TIFF 결과를
   확인한다. 처리 중 종료도 정상 완료되는지 확인한다.
5. 문제가 있으면 정보/지원 보고서의 미리보기 큐·작업·복사·입력→표시 수치와 버전, 화면
   배율, 조작 종류를 남긴다. 표시 수치는 광자 지연이 아니며 표본이 없으면 측정 전이다.

RTX 5080/Dx12 해결 여부는 아직 미확정이다. Vulkan 정상 사용과 별도로
[기존 Dx12 진단](detail-pipeline.md)을 따른다. Linux GTX 1070 결과를 Windows 통과로
대신하지 않는다.
