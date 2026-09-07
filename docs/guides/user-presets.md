# 사용자 보정 사전 설정 — Windows 재개 안내

2026-09-07 · [로드맵 15](../roadmaps/roadmap_15.md) · [Linux 검증](../validation/user-presets.md).
현재 오너 테스트는 재개 대기다. 지금 추가 실행을 요청하는 문서가 아니다.

로드맵 17부터 저장·이름 입력·목록 다시 읽기·이동 버튼은 사용자 탭의 **‘저장·이름·이동 관리’**를 열어 사용한다.
이름/그룹 탐색과 최근 강도는 [반복 안내](user-preset-repeat.md)를 참고한다.

로드맵 18부터 사전 설정의 ‘선택 N장에 적용’은 **적용 전 검토**를 연다. 대상·숫자를 확인한 뒤
‘검토한 사진에 적용’으로 확정한다. [일괄 검토·결과 안내](batch-preset-review.md)를 참고한다.

## 실행 (Windows / PowerShell)

기존 [빌드 환경](run-studio.md)과 시험용 RAW·카탈로그 복사본을 사용한다.

```powershell
git switch dev
git pull --ff-only
cargo build -p studio --release --features libraw
$env:PHOTO_CATALOG_PATH = Join-Path $env:TEMP 'studio-o15\catalog.sqlite'
New-Item -ItemType Directory -Force (Split-Path $env:PHOTO_CATALOG_PATH) | Out-Null
.\target\release\studio.exe --version
.\target\release\studio.exe
```

## 저장하고 다른 사진에서 사용하기

1. 사진을 보정한 뒤 ‘사전 설정’ → ‘사용자’를 연다. 이름을 입력하고 명암·WB·HSL 중
   저장할 그룹을 체크한 뒤 ‘현재 보정 저장’을 누른다. 패널을 연 시점의 확정 보정을 저장한다.
   사진 저장과 정의 저장은 별개이며 미리 보고 있는 후보는 저장 대상이 아니다.
2. 같은 카탈로그의 다른 사진에서 사용자 이름을 선택하고 강도·‘적용 전 보기’로 비교한다.
   ‘설명·바뀌는 값’은 정확한 숫자 차이를 보여주며 ‘정밀 검토’는 입력 도구로 넘긴다.
   정밀 입력은 ‘반영’ 전까지 사진을 바꾸지 않는다. ‘취소’는 기준 보정으로 복귀한다.
3. ‘적용’은 한 번의 undo/redo 대상이다. ‘선택 N장에 적용’은 현재 페이지에서 체크한 각 사진의
   보정에 적용한다. 현재 사진의 미저장 값을 먼저 저장하며 충돌한 사진은 실패로 남긴다.
4. 이름을 고르고 위 입력칸에 새 이름을 적어 ‘이름 변경’을 누른다. 삭제는 ‘삭제…’ →
   ‘삭제 확인’으로 진행한다. 이미 보정한 사진은 이름 변경·삭제·재시작 후에도 최종 숫자를 유지한다.

이름은 앞뒤 공백을 제거한 1~80 UTF-8 바이트이며 제어 문자와 대소문자만 다른 중복을 거부한다.
한글은 보통 한 글자 3바이트다. 최대 64개/파일 64KiB다. 명암에는 노출·레벨·헤드룸도 포함한다.
강도는 대상 기준과 저장 목표 사이를 보간한다. 상대 WB와 HSL도 선택 그룹 전체의 목표값이다.
카메라 곡선·구도·선별·출력 조건은 대상 사진 것을 유지한다. 같은 RAW의 해시 확인 재현이나
다른 사진에서 동일한 색 보증은 아니다. 기본 제공 즐겨찾기/최근 목록과 사용자 목록은 별개다.

## 파일 보존과 복구

정의는 카탈로그 옆 `catalog.sqlite.presets.json`에 즉시 저장한다. DB 백업 기능에는 포함되지 않는다.
앱을 모두 정상 종료한 뒤 카탈로그와 이 파일을 함께 별도 백업한다. 현재 파일은 카탈로그의
절대 경로에 묶이므로 같은 원래 경로의 파일 복구에 사용한다. 다른 경로/PC에는
[정의 이동·백업](preset-transfer.md)에서 별도 이동 파일을 내보내고 검토해 가져온다.

```powershell
# 모든 studio 창을 종료한 뒤, 기존 백업을 덮지 않는 새 폴더에 보관한다.
$backupDir = Join-Path $env:TEMP ('studio-o15-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory $backupDir | Out-Null
Copy-Item -LiteralPath $env:PHOTO_CATALOG_PATH -Destination $backupDir
Copy-Item -LiteralPath ($env:PHOTO_CATALOG_PATH + '.presets.json') -Destination $backupDir
```

다른 실행이 먼저 파일을 바꾸면 기존 정의를 덮지 않고 오류를 표시한다. ‘목록 다시 읽기’는
초안을 취소하고 최신 파일을 검토한다. 외부 파일을 실시간 감시하지 않으므로 다시 읽기 전의
미리보기/일괄 요청은 화면에 로드한 정의 스냅숏을 사용한다. 손상/미래 버전/다른 카탈로그 파일은
보존하며 저장을 막는다. 오류 파일은 먼저 별도 보관한 뒤 앱을 모두 종료하고 백업을 복원한다.
남은 `.presets.json.lock`은 활성 실행이 없음을 확인하고 잠금 파일도 보관한 뒤 제거한다.
활성 실행 중인 잠금을 제거하지 않는다. 테스트용 파일로만 장애 시나리오를 수행한다.

## 오너 확인 항목

| 항목 | 조작·기대 결과 |
|---|---|
| O15-1 정의 수명 | 저장 즉시 재시작·한글 이름/중복 거부·이름 변경/삭제 확인·기존 보정/RAW 불변 |
| O15-2 보정 | 서로 다른 사진의 그룹·강도 0/37/100·고정 전후/취소·정밀 검토·단일 undo·곡선/구도 유지 |
| O15-3 충돌/복구 | 두 실행의 정의 저장 충돌/다시 읽기·손상/남은 잠금 보존·선택 일괄 부분 실패/undo·DB 복원 후 목록 분리 |
| O15-4 화면 | D3D12·800×600 논리 창·DPI 100/150/200%·실제 포인터/키보드·입력칸/스크롤·저장 중 반응성 |

실행 커밋·Windows/GPU/드라이버·DPI·사진/캐시 조건·기대/실제·예외와 시간을 남긴다.
[O14 한 촬영분](photo-workflow.md)에 이어 확인하고 실제 확인한 기존 항목에만 결과를 연결한다.
Linux 검증은 Windows 파일 잠금/원자 교체·D3D12·사용성 판정을 대신하지 않는다. CI는 실행하지 않는다.
