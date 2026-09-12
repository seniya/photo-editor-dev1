# 원본 준비·출력 중 응답성 — Windows 오너 안내

Linux 개발 검증과 Windows 오너 결과는 별도다. 현재 추가 실기를 요구하지 않으며
오너 테스트 재개 시 프로젝트 폴더 PowerShell에서 한 줄씩 실행한다.

```powershell
git pull --ff-only
cargo build --release -p studio --features libraw
$env:WGPU_BACKEND = "dx12"
.\target\release\studio.exe
```

실패하면 다음 명령으로 진행하지 않는다. 기존 DXC 준비는 [실행 안내](dx12-startup.md)를 따른다.

1. Sony ARW를 열고 다른 사진을 왕복한다. 기존 사진 혼입 없이 최종 선택이 표시되는지 확인한다.
2. 원본 크기 PNG/TIFF 출력 중 목록·다른 사진·보정 저장을 실행한다. 출력은 요청 당시 보정이며
   이후 편집은 저장 후 재실행에서 유지되는지 확인한다.
3. 출력 취소 후 다음 출력과 저장을 확인한다. 출력 중 정상 종료는 취소·자원 정리를 기다린다.
4. 테스트 복사본의 원본 디스크 분리/파일 변경 후 오류를 확인하고 정상 파일을 다시 연다.
5. 실행 커밋, Windows/GPU/드라이버, 실제 백엔드, RAW/출력 조건과 체감 지연을 기록한다.

LibRaw 호출·OS 읽기는 강제 중단하지 않는다. 지원 보고서의 논리 센서/GPU 바이트와
작업 관리자의 RAM/VRAM은 서로 다른 측정이다. Linux 작업자 응답 수치는 Windows 창 지연이 아니다.
