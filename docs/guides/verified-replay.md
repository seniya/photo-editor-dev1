# 원본을 확인하고 재현 기록 불러오기 — Windows O12

재현 JSON은 RAW 내용과 전체 보정을 함께 확인하는 파일이다. **다른 카탈로그에 등록한 같은
RAW**에서도 검토할 수 있다. 기존 Markdown 읽기 기록이나 같은 사진용 숫자 묶음과는 별도다.

## Windows 실행

[개발 도구·LibRaw 준비](run-studio.md)를 마친 PowerShell에서 실행한다.

```powershell
git switch dev
git pull --ff-only
cargo build -p studio --release --features libraw
$replayRoot = Join-Path $env:USERPROFILE 'Pictures\studio-o12'
New-Item -ItemType Directory -Force $replayRoot | Out-Null
.\target\release\studio.exe --catalog (Join-Path $replayRoot 'source.sqlite')
```

탐색기에서 테스트용 RAW 복사본을 준비하고 앱으로 가져온다. 기존 작업을 사용할 때는 DB와
작업 공간 파일을 함께 백업한다. 원본 작업본을 실패 재현에 사용하지 않는다.

## 저장 → 다른 카탈로그 검토 → 반영

1. 사진에 보정을 적용한다. 곡선이 필요한 표본은 ‘정밀 값 → 카메라 곡선’에서 사용을 켜고
   R 16/32를 33000으로 입력해 반영할 수 있다. 출력 창에서 PNG·긴 변 320 등 비교 조건을 정한다.
2. ‘정밀 값 → **재현 JSON 저장…**’을 누른다. 현재 반영된 보정을 먼저 저장한 뒤 새 JSON 파일을
   만든다. 정밀 입력 중 미반영 초안은 기록하지 않는다. 같은 이름의 파일은 덮지 않는다.
3. 정상 종료 후 같은 실행 파일로 별도 카탈로그를 연다.

   ```powershell
   .\target\release\studio.exe --catalog (Join-Path $replayRoot 'target.sqlite')
   ```

   같은 RAW를 가져온다. 파일 위치가 달라도 바이트가 같으면 된다. 복사본을 준비할 때 RAW만
   복사하고 XMP를 함께 가져오지 않으면 중립에서 재현하기 쉽다. 기존 XMP를 읽었다면 초기 보정을
   확인하거나 테스트 카탈로그에서 ‘초기화’한 뒤 진행한다.
4. 대상 사진에서 ‘정밀 값 → **재현 JSON 불러오기…**’로 기록을 선택한다. 원본 전체를 확인하는
   동안 취소할 수 있다. 파일 선택 취소/검증 실패는 기존 편집과 입력을 유지한다.
5. 성공하면 정밀 창에서 변경 값과 곡선을 확인한다. **원본 확인 완료 · 출력 조건 확인**을 펼쳐
   기록/현재 GPU 및 출력 형식·품질·긴 변을 비교한다. 사진은 아직 바뀌지 않았다.
   로드맵 13부터는 [사진 비교·명시적 출력 재사용](replay-comparison.md)을 함께 제공한다.
6. ‘반영’을 누르면 원본 전체를 다시 확인한다. 성공하면 보정이 한 번에 반영된다.
   검토 후 수동으로 수정한 초안도 같은 원본 확인을 거친다. Ctrl+Z/Y로 한 번 되돌리고 재실행한다.
7. 출력 재사용을 선택하지 않으면 조건은 그대로다. 출력 창에서 직접 맞추거나, 로드맵 13의
   ‘반영·저장 후 이 조건으로 출력 창 열기’를 명시적으로 선택해 새 PNG를 내보낸다. 저장/정상 종료/재시작 후에도 최종 보정은 유지된다.

```powershell
Get-FileHash (Join-Path $replayRoot 'source.png') -Algorithm SHA256
Get-FileHash (Join-Path $replayRoot 'imported.png') -Algorithm SHA256
```

## 확인과 취소의 범위

- 파일 이름/사진 ID가 아니라 **SHA-256과 바이트 수**를 확인한다. 다른 원본·손상 파일·잘못된
  곡선/숫자·64KiB 초과·다른 형식/실행본은 거부한다. 현재 보정/XMP를 덮지 않는다.
- 같은 실행본에서 사용한다. 다른 소스 커밋·OS·아키텍처·LibRaw 피처의 기록은 거부한다.
  GPU/드라이버가 달라지면 같은 숫자라도 픽셀 일치를 보장하지 않는다.
- JSON에 기록된 경로를 자동 열거나 출력 파일을 덮는 기능은 없다. 실제 경로/카탈로그 ID는
  재현 JSON에 담지 않는다. 기존 Markdown과 v1/v2 숫자 묶음은 각각 기존 도구를 사용한다.
- ‘재현 작업 취소’는 해시 청크 경계에서 중단하고 늦은 반영 결과도 폐기한다. JSON 저장은
  원자 공개가 이미 끝났다면 저장 완료를 알리고 만들어진 파일을 유지한다.
- RAW 확인은 확인 시점의 내용이다. 외부 프로그램의 이후 변경을 계속 잠그는 기능은 아니다.
  검토/재검사 중 원본 또는 편집이 바뀌면 다시 불러온다.

## 오너 확인 O12

- **O12-1**: 다른 카탈로그의 동일 RAW 복사본에서 곡선·정밀 값 검토/반영·undo/redo·저장 재개·PNG 비교.
- **O12-2**: 다른 RAW·손상/큰 JSON·다른 버전·잘못된 곡선·기존 목적 파일에서 오류와 기존 편집/파일 보존.
- **O12-3**: 큰 RAW의 검토/반영 중 취소, 검토 후 테스트 RAW 변경 또는 외부 DB 편집 시 반영 거부.
- **O12-4**: 800×600 논리 창·DPI 100/150/200%, 파일 선택·조건 펼치기·스크롤·정밀 입력·고정 버튼·D3D12.

실행 커밋·Windows/GPU/DPI·파일/단계·예상/실제 결과와 원본 확인 시간을 남긴다.
[Linux 검증](../validation/verified-replay.md), [오너 작업](../OWNER-ACTIONS.md).
O4~O11/C1·E2c·Sony 밝은 원본·Nikon HE·법률/출시 판정은 별도다.
