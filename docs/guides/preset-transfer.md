# 사용자 사전 설정 이동·백업 — Windows 재개 안내

2026-09-07 · [로드맵 16](../roadmaps/roadmap_16.md) · [Linux 검증](../validation/preset-transfer.md).
Windows 오너 테스트는 재개 대기다. 지금 추가 실행을 요청하지 않는다.

로드맵 17부터 저장·이름 입력·목록 다시 읽기·이동 버튼은 사용자 탭의 **‘저장·이름·이동 관리’**를 열어 사용한다.
이름/그룹 탐색과 최근 강도는 [반복 안내](user-preset-repeat.md)를 참고한다.

## 실행 (Windows / PowerShell)

기존 [빌드 환경](run-studio.md)과 시험용 RAW·카탈로그 복사본을 사용한다.

```powershell
git switch dev
git pull --ff-only
cargo build -p studio --release --features libraw
$env:PHOTO_CATALOG_PATH = Join-Path $env:TEMP 'studio-o16-source\catalog.sqlite'
New-Item -ItemType Directory -Force (Split-Path $env:PHOTO_CATALOG_PATH) | Out-Null
.\target\release\studio.exe --version
.\target\release\studio.exe
```

## 내보내고 다른 카탈로그에서 가져오기

1. 사진을 열고 ‘사전 설정’ → ‘사용자’에서 [사용자 정의](user-presets.md)를 저장한다.
2. ‘정의 내보내기…’를 누르고 보관할 항목을 체크한다. 각 ‘그룹·정확한 값’을 열어 이름과
   숫자를 확인한다. ‘새 파일로 내보내기…’에서 새 파일명을 지정한다. 기존 파일을 선택하면
   덮어쓰지 않고 실패한다. 파일 선택 취소는 검토를 유지하고 ‘정의 이동 취소’는 검토를 닫는다.
3. 앱을 정상 종료하고 아래처럼 다른 시험 카탈로그를 연다. 사진을 하나 열어 ‘사전 설정’ →
   ‘사용자’ → ‘정의 가져오기…’에서 앞의 이동 JSON을 선택한다.
4. 가져올 이름·그룹·숫자를 확인한다. 기존 이름과 겹치면 해당 이름 입력칸을 직접 수정하거나
   체크를 해제한다. 선택한 항목끼리도 이름이 겹치면 안 된다. 이름은 앞뒤 공백 없는 1~80 UTF-8
   바이트이며 제어 문자를 허용하지 않는다. 기존 정의와 합쳐 최대 64개다.
5. ‘선택을 한 번에 추가’가 성공하면 목록에 새 정의가 생긴다. 사진 보정은 바뀌지 않는다.
   사용할 정의를 고르고 기존 강도·전후 비교·‘적용’/정밀 검토를 별도로 실행한다.
6. 정상 종료·재실행 뒤 정의/최종 보정을 확인한다. 이동 파일 원문과 출발 카탈로그는 유지된다.

```powershell
# 첫 앱을 정상 종료한 다음 실행한다.
$env:PHOTO_CATALOG_PATH = Join-Path $env:TEMP 'studio-o16-target\catalog.sqlite'
New-Item -ItemType Directory -Force (Split-Path $env:PHOTO_CATALOG_PATH) | Out-Null
.\target\release\studio.exe
```

## 백업·실패 복구

정의 이동 파일은 내부 `catalog.sqlite.presets.json`과 다른 형식이다. 내부 파일을 편집해
경로/ID를 바꾸지 말고 앱에서 내보낸 이동 파일을 별도 백업한다. DB 백업에는 정의가 자동
포함되지 않는다. 같은 위치 복구를 위한 [기존 내부 파일 보관 절차](user-presets.md#파일-보존과-복구)는 유지된다.

검토한 값의 스냅숏을 추가하므로 검토 뒤 원문 파일이 바뀌어도 본 내용이 달라지지 않는다.
대상 정의 파일이 다른 실행에서 바뀌면 전체 추가를 거부한다. ‘정의 이동 취소’ → ‘목록 다시 읽기’
후 다시 가져와 검토한다. 손상/미래 버전/64KiB 초과/읽기 전용/남은 잠금은 기존 파일을 보존한다.
잠금 복구는 모든 실행을 종료하고 파일을 먼저 보관한 뒤 [기존 안내](user-presets.md)를 따른다.
제출한 작은 파일 작업은 완료를 기다린다. 검토/파일 선택 취소는 제출 전에 사용한다.

이동 형식은 명암·상대 WB·HSL의 목표값만 담는다. 대상 사진의 곡선·구도·선별은 유지된다.
다른 사진의 같은 색이나 다른 엔진의 픽셀 일치를 보증하지 않는다. 같은 RAW 전체 재현은
[원본 확인 재현](verified-replay.md)을 사용한다. 외부 XMP/타사 프리셋은 가져오지 않는다.

## 오너 확인 항목

| 항목 | 조작·기대 결과 |
|---|---|
| O16-1 이동 | 한글 경로·일부 선택·정밀 값 검토·새 파일·다른 카탈로그 가져오기·정상 재개 |
| O16-2 충돌 | 중복 이름 수정/제외·64개 상한·전체 추가/실패·기존 정의/사진/원문 불변 |
| O16-3 복구 | 기존 목적지·검토/파일 선택 취소·손상/미래 버전·두 실행·남은 잠금·읽기 전용 보존 |
| O16-4 화면 | 800×600 논리 창·DPI 100/150/200%·파일 대화상자·키보드/포인터·스크롤·D3D12 적용 |

실행 커밋·Windows/GPU/드라이버·DPI·기대/실제와 예외를 기록한다. Linux의 파일/실제 GPU
검사와 Windows 파일 교체·네이티브 대화상자·사용성 판정은 구분한다. CI는 실행하지 않는다.
