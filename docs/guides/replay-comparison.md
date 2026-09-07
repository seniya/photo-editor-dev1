# 재현 초안 전후 비교·출력 조건 재사용 — Windows O13

현재 오너 테스트는 불가하여 **대기**다. 아래는 테스트를 재개할 때 사용할 Windows/PowerShell
절차이며 지금 실행을 요청하지 않는다. Linux 개발 결과는 [별도 검증](../validation/replay-comparison.md)에 있다.

## 실행 준비

[Windows 개발 환경 준비](run-studio.md) 후 같은 실행본으로 기록 저장·불러오기를 진행한다.

```powershell
git switch dev
git pull --ff-only
cargo build -p studio --release --features libraw
.\target\release\studio.exe --version
$comparisonRoot = Join-Path $env:USERPROFILE 'Pictures\studio-o13'
New-Item -ItemType Directory -Force $comparisonRoot | Out-Null
.\target\release\studio.exe --catalog (Join-Path $comparisonRoot 'source.sqlite')
```

기존 작업과 분리한 RAW 복사본을 사용한다. [O12 절차](verified-replay.md)로 한 사진의 보정과
재현 JSON을 저장한다. 출력 창에서 PNG·긴 변 320을 정해 원래 PNG도 새 파일에 출력해 둔다.
정상 종료 후 별도 카탈로그를 열어 같은 RAW를 가져오고 재현 JSON을 불러온다.

```powershell
.\target\release\studio.exe --catalog (Join-Path $comparisonRoot 'target.sqlite')
```

## O13-1 — 사진과 숫자/곡선 비교

- 성공하면 오른쪽에 ‘재현 검토’ 패널이 열린다. 현재 보정은 유지되고 ‘사진 비교’는 꺼져 있다.
- ‘사진 비교’를 켜면 미반영 초안, ‘적용 전 보기’를 켜면 검토 시작 시점의 보정이 보인다.
  여러 번 바꿔도 기준은 이동하지 않는다. 초안을 조절한 뒤 다시 기준/초안을 비교한다.
- 그룹/스크롤로 노출·WB·구도와 카메라 곡선을 수정한다. 입력값과 사진의 자르기·수평까지
  함께 바뀌는지 확인한다. 잘못된 숫자나 역전 곡선은 오류 안내와 현재 보정 표시로 바뀐다.
- 닫기/Escape 뒤에는 현재 보정으로 돌아온다. 비교만 한 경우 저장 값·선별·undo는 늘지 않는다.
  숫자/곡선 변경을 반영하면 한 번의 undo/redo로 되돌린다. 검토 패널 안에서는 전역 단축키 대신
  입력칸 자체의 편집 동작을 사용하며, 사진 이력 단축키는 패널을 닫은 뒤 확인한다.
- 800×600 논리 창 및 DPI 100/150/200%에서 사진·비교 버튼·반영/닫기/출력 선택을 확인한다.
  값이 많으면 가운데 목록을 스크롤한다. 비교와 반영 버튼은 스크롤 밖에 있다.

## O13-2 — 명시적 출력 조건 재사용

- 출력 재사용을 선택하지 않고 반영하면 현재 출력 조건과 출력 창은 그대로다.
- 원 기록과 픽셀을 대조할 때는 JSON을 다시 불러와 초안을 추가 수정하지 않는다.
  ‘기록 조건’의 형식/품질/긴 변을 보고 **‘반영·저장 후 이 조건으로 출력 창 열기’**를 선택해 반영한다.
- 원본 재검사·저장 성공 뒤 현재 사진 한 장의 출력 창이 열린다. 기록의 세 조건과 기존 접미사를
  확인한다. 폴더는 새로 고르거나 ‘최근 폴더 사용’을 별도로 누른다. 이때까지 자동 출력은 없다.
- 대상 충돌이 있으면 폴더/접미사를 바꾼다. ‘내보내기’로 새 파일을 만든 뒤 원래 PNG와 비교한다.

```powershell
Get-FileHash (Join-Path $comparisonRoot 'source.png') -Algorithm SHA256
Get-FileHash (Join-Path $comparisonRoot 'imported.png') -Algorithm SHA256
```

파일명은 실제 출력한 이름으로 바꾼다. 같은 실행본·원본·전체 보정·출력 조건에서 비교한다.
초안을 수정했거나 GPU/드라이버가 달라지면 원 기록과의 픽셀 일치를 약속하지 않는다.
출력 창 취소 뒤에도 가져온 조건은 앱 설정에 남고 사진 undo/redo와 별개다.

## O13-3 — 취소·실패·작업 재개

- 원본 재검사 중 ‘재현 작업 취소’: 초안 입력은 남되 사진 비교는 꺼지고 보정/출력 조건은 유지된다.
- 복사한 시험용 RAW/카탈로그에서만 원본 교체·외부 DB 변경을 재현한다. 다른 내용/revision은
  거부하며 출력하지 않아야 한다. 전체 원본 확인은 확인 시점의 내용이며 이후 외부 쓰기를 잠그지 않는다.
- 후속 저장 실패는 이미 반영된 미저장 보정을 남기고 오류를 알린다. 출력 창/조건은 바꾸지 않는다.
  오류를 해결하고 저장한다. 출력 재사용이 필요하면 기록을 다시 불러와 명시적으로 선택한다.
- 출력 취소·동명 파일·폴더 경합·재실행 후 보정/선별 보존도 확인한다. 기존 RAW/XMP/출력 파일을
  시험 전에 복사해 비교하며 원본 작업본으로 장애를 재현하지 않는다.

## 결과 기록

실행 커밋·Windows/GPU/드라이버·실제 D3D12 백엔드·DPI·RAW/캐시 조건, 실행 단계와 기대/실제
결과·PNG 해시를 기록한다. 입력→화면 지연과 RAM/VRAM은 전체 창 기준으로 별도 측정한다.
Linux 헤드리스 현상 시간·캡처를 Windows 통과로 대체하지 않는다. 기존 색/카메라/출시 판정도 별도다.
