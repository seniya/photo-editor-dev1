# 후속 개발선 Windows 오너 확인 (로드맵107~120)

> 작성: 2026-09-24 · 브랜치 `followup/roadmap-108-116` · 오너 조치: [OWNER-ACTIONS G](../OWNER-ACTIONS.md#g-후속-개발선-로드맵107120-windows-확인)

v1 후보와 분리된 후속 개발선의 기능을 Windows에서 확인하는 통합 안내서다. 여기의 모든 기능은
**Linux 개발 머신(GTX 1070/Vulkan)에서만 검증되었고 Windows 결과는 아직 없다.** 이 확인은 v1 출시를
막지 않으며, v1 통합 검사는 [W1~W6 절차](v1-owner-validation.md)를 따로 따른다.

## 1. 시작 전 주의

- **DB가 되돌릴 수 없게 올라간다.** v1 DB(v6)는 로드맵110에서 v7, 로드맵117에서 v8로 이행된다.
  이행 전 백업은 자동으로 만들어지지만, **v8 DB는 v1 실행본과 이전 후속 빌드(v7)로 열리지 않는다.**
- **편집 형식도 올라간다.** 수동 마스크 편집은 PED8, 래스터 마스크가 있는 편집은 DB에 PED9·XMP에 `MasksV2`로
  저장되며 이전 후속 빌드에서는 오류로 거부된다. 사전 설정 v3·작업 공간 v9·재현 JSON v7도 구형 실행본에서 쓸 수 없다.
- XMP의 모르는 필드는 구형 앱에서 무시될 수 있으므로 **구형 앱과 왕복 편집하지 않는다.**
- 실제 작업 DB는 쓰지 않는다. 앱을 닫은 상태에서 **복사한 DB** 또는 새 시험 카탈로그로 연다.
- 구버전으로 돌아갈 때는 해당 앱에서 만든 **이전 DB 백업을 별도 경로에 복원**한다([복귀 지침](update-rollback.md)).
  자동 DB 다운그레이드는 없다.
- 무결성 점검의 격자 정리(4.5절)는 되돌릴 수 없다. 원본 DB에서 먼저 실행하지 않는다.

## 2. 빌드와 실행 (PowerShell)

Rust/MSVC·Python3.11+가 준비된 PowerShell에서 저장소 루트로 이동해 실행한다. 실패하면 다음 줄로 넘어가지 않는다.
LibRaw 준비 등 기본 설정은 [실행 안내](run-studio.md)를 따른다.

```powershell
git fetch origin
git switch followup/roadmap-108-116
git pull --ff-only
cargo build --locked --release -p studio --features libraw
if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
python scripts\fetch-dxc.py
if ($LASTEXITCODE -ne 0) { throw 'DXC 준비 실패' }
git rev-parse HEAD
.\target\release\studio.exe --version
Get-FileHash .\target\release\studio.exe -Algorithm SHA256
```

시험 카탈로그를 준비한다. 기존 DB를 복사할 때는 앱을 모두 닫은 뒤 `-wal`/`-shm` 파일이 있으면 함께 복사한다.

```powershell
$trial = Join-Path $env:LOCALAPPDATA ('photo-followup-trial-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $trial | Out-Null
# 새 카탈로그로 시작하려면 이 줄은 건너뛴다.
Copy-Item "$env:LOCALAPPDATA\photo-editor-dev1\catalog.sqlite*" $trial
$env:WGPU_BACKEND = 'dx12'
$env:WGPU_DX12_COMPILER = 'dxc'
.\target\release\studio.exe --catalog "$trial\catalog.sqlite"
```

환경 변수는 현재 PowerShell 창에만 적용된다. 새 창에서는 다시 지정한다. NR 응답 비교(4.6절)를 위해
이전 커밋 실행본이 필요하면 `git switch --detach <커밋>`으로 빌드한 `studio.exe`를 다른 폴더에 복사해 두고,
같은 시험 DB의 **또 다른 복사본**으로 연다.

## 3. 공통 기록 항목

모든 시나리오에 다음을 남긴다: `git rev-parse HEAD`와 `--version` 출력, `studio.exe` SHA256, Windows 버전,
GPU/드라이버, 앱 정보의 실제 백엔드(Dx12/DynamicDxc), 화면 배율·창 크기, 사진(카메라·파일명·해상도).
실패하면 추가로 **재현 순서, 화면 캡처, 오류 문구 전문, 출력 파일 해시, 가능하면 원본 RAW**를 남긴다.
멈춤이면 작업 관리자의 studio 프로세스 상태와 PowerShell 마지막 로그를 남긴다.

## 4. 확인 시나리오

### 4.1 영속 이력·사진 간 작업 되돌리기 (로드맵110, 기존 #73)

- [ ] 두 사진을 가져와 첫 사진의 노출/대비를 여러 번 바꾸고 Ctrl+Z로 한 단계 돌아간 뒤 저장한다.
  정상 종료·재시작 후 보정 이력의 현재 위치/redo와 Ctrl+Z/Y가 그대로여야 한다.
- [ ] 이력에서 다른 시점을 **선택만** 하면 사진·저장·출력이 바뀌지 않아야 한다. `선택 시점 복원 검토`→변경 값 확인→
  `검토한 시점 적용` 뒤 Ctrl+Z 한 번으로 적용 전으로 돌아가야 한다.
- [ ] 두 사진에 일괄 보정 후 Ctrl+K에서 `사진 간 작업 되돌리기`를 검색한다. 체크한 저장 작업만 되돌아가고 별점/플래그는 보존된다.
- [ ] 검토를 연 채로 다른 앱 실행에서 한 사진을 변경·저장한 뒤 첫 실행에서 적용한다. 그 사진은 충돌로 남고
  다른 사진만 되돌아가야 한다. `다시 검토`도 충돌을 무조건 승인하지 않아야 한다.
- [ ] 저장 후 작업 관리자로 강제 종료·재시작, 카탈로그 백업→새 경로 복원, 작업 묶음 왕복. 저장된 값은 남고 RAW 바이트는 불변.
  저장 전 미저장 입력은 강제 종료 복구 범위가 아니다.
- [ ] v1 DB(v6) 사본을 열 때 이행 전 백업이 생기는지, XMP pending/재시도 뒤 현재 편집이 맞는지 확인한다.

### 4.2 자유 곡선·그레이딩·수동 마스크 (로드맵111/112, 기존 #74)

- [ ] 색상 탭 자유 곡선에서 마스터/RGB 점 추가·이동·삭제(최대 8점, 선형 광량 기준)와 숫자 입력 결과가 같다.
- [ ] 국소 마스크 슬롯1~4에서 선형/방사형/브러시를 고르고 노출EV를 올린 뒤 `사진 위에서 그리기`를 켠다.
  빨간 오버레이는 출력에 포함되지 않는다. 브러시 크기/경도/불투명도·지우개·반전·비활성·Escape/undo/redo.
  브러시당 16선분 상한에 도달하면 다른 슬롯을 쓰거나 브러시를 지운다.
- [ ] EXIF 회전 사진, 자르기/수평/렌즈 보정, 확대/팬에서 마스크가 같은 원본 위치에 남는다. 사진을 이동하면
  그리기가 자동 해제되고 눌린 포인터가 다음 사진에 선분을 만들지 않는다.
- [ ] 정밀 입력값 복사/검토·재현 JSON·저장/재시작·영속 이력 복원·백업 복원 후 값이 같다.
- [ ] PNG/JPEG/TIFF 출력이 화면과 같다. 60MP 사진이 있으면 RAM/VRAM·시간도 적는다.

### 4.3 마스크 복사·사전 설정 (로드맵112 후속)

- [ ] 일괄 도구에서 `마스크 전체 교체`를 명시 선택하면 원본 상대 위치로 네 슬롯이 교체된다. 기본(제외)은 대상 마스크를 보존하고,
  빈 원본을 명시 복사하면 대상 마스크가 지워진다.
- [ ] 사용자 사전 설정의 `마스크 포함`: 강도 0%는 대상 유지, 1~100%는 원본 형태로 교체하고 효과 강도를 조절한다.
- [ ] 정의 내보내기/가져오기, 일괄 취소, 단일/일괄 undo, 저장/재시작 후 결과가 유지된다.

### 4.4 래스터 마스크·칠하기 미리보기 (로드맵118/119, 기존 #75·#76)

- [ ] `래스터` 버튼으로 격자 슬롯을 만들거나 브러시 슬롯에서 `래스터로 변환`을 누른다(긴 변 1024칸, 선분 상한 없음).
- [ ] `사진 위에서 그리기`로 20번 이상 긋는다. **칠하는 동안에도 사진 미리보기가 따라 밝아지고**, 놓은 뒤 결과가 그대로이며,
  칠하는 중 Esc는 그 동작만 버리고 미리보기를 되돌린다. 획이 많을 때 끊김 체감을 적는다.
- [ ] `격자 비우기`·undo/redo·저장/재시작. 노이즈 감소를 켠 상태에서도 같은 위치가 밝아진다.
- [ ] Dx12에서 화면·PNG/JPEG/TIFF 출력의 래스터 적용 위치가 같다.
- [ ] 격자 누락: 래스터 마스크 사진의 XMP를 **복사한 별도 폴더**에서 새 DB로 가져온다. 마스크 패널에 누락 경고가 보이고,
  화면에는 적용되지 않으며, 출력·썸네일 생성이 오류로 거부되어야 한다.

### 4.5 사용되지 않는 격자 정리 (로드맵119, 기존 #76)

**복사한 DB**에서만 실행한다.

- [ ] 4.4처럼 여러 번 긋고 마스크를 해제·저장한 뒤 `카탈로그 무결성 점검`을 실행한다.
- [ ] `사용되지 않는 마스크 격자 N개 정리`를 누르고 다시 점검해 0개인지 확인한다.
- [ ] 정리 뒤에도 이력 되돌리기·마스크 포함 사전 설정 적용이 격자를 보여 준다. 카탈로그 백업/작업 묶음에 격자가 함께 옮겨진다.
- [ ] 사전 설정 파일(`*.presets.json`)을 손상시킨 복사본에서는 정리 버튼이 없고 사유가 표시된다.

### 4.6 노이즈 감소 미리보기 응답 (로드맵118~120, 기존 #75~#77)

화면 맞춤 보기에서 노이즈 감소를 켜고 슬라이더를 움직여 **이전 커밋 실행본과 체감 응답을 비교**한다.
결과 화면·PNG 출력은 이전과 같아야 한다(속도만 달라지고 픽셀은 동일하게 설계됨).

- [ ] 렌즈 보정 끔: 확대(100%)에서도 결과가 같게 보인다.
- [ ] 렌즈 보정(왜곡 또는 비네팅) 켬 + 노이즈 감소: 화면과 PNG 출력이 같다.
- [ ] DJI FC6310 DNG(또는 위치별 블랙을 가진 다른 DNG): 이전 커밋 `14d0c12`와 비교해 검은 부분이 뜨거나 색이 바뀌지 않는다.
- [ ] 노이즈 감소를 켠 채 **색온도(WB) 슬라이더**를 움직인다: 이전 커밋 `a74ace5` 실행본보다 끊김이 줄고, 같은 값에서 화면·PNG 출력이
  같다(roadmap_121 B4, [ADR-0123](../adr/ADR-0123-디테일-선형-작업면의-WB-분리와-작업면-재사용.md)). Dx12에서 새 셰이더가 시작 오류 없이 컴파일된다.

Linux 측정값(예: 20MP 1/5 NR 전체 74.3→26.6ms, 렌즈 켬 73→46ms, DJI 1/4 72.7→40.6ms, NR 켬 WB 변경 38.6→3.8ms)은 Windows 입력→표시 판정이 아니다.
체감 결과와 함께 비교한 두 커밋을 적는다.

### 4.7 개발용 설치 EXE·서명 업데이트 (로드맵115)

실제 배포 판정이 아니라 개발 도구의 Windows 동작 확인이다. 절차는 원문을 따른다.

- [ ] [개발 설치 EXE](development-installer.md): 검증된 패키지 폴더로 `setup.exe`를 만들어 표준 사용자 권한으로 설치·실행·제거한다.
  한글/공백 경로, 기존 파일이 있는 폴더 거절, 실행 중 잠금, 제거 후 카탈로그·RAW 보존, Dx12 실행을 확인한다.
- [ ] [사용자 설치 EXE](development-installer.md#사용자-설치-exe) (ADR-0124): `package-studio.ps1 -Installer`로 만든
  `photo-editor-<commit>-win64.exe`로 표준 사용자 설치 → 시작 메뉴·바탕 화면 실행 → 설정 > 앱 표시(이름·버전·크기) 확인.
  다른 commit으로 같은 폴더에 재설치해 카탈로그·편집이 유지되는지, 앱 실행 중 설치/제거가 거절되는지 확인한다.
  제거는 먼저 데이터 보존(기본)으로, 이어서 복사한 카탈로그로 "사용자 데이터" 선택 제거를 시험한다. **실제 카탈로그로 데이터 삭제를 시험하지 않는다.**
- [ ] [서명 업데이트 staging](signed-update-development.md): 시험 fixture로 새 commit 폴더에만 staging되고
  기존 버전·DB가 바뀌지 않는지 확인한다. 테스트 키를 실배포 키로 쓰지 않는다.

NSIS 런타임 고지·배포 서명·제품 경로는 [OWNER-ACTIONS B](../OWNER-ACTIONS.md#b-v1-출시-정책과-통합-판정-기존-70)의 결정에 연결된다.

### 4.8 공통 입력·배율

- [ ] 4.1~4.4의 주요 조작을 800×600 논리 창과 일반 창, DPI 100/150/200%에서 반복한다.
- [ ] Tab/Space/Escape, Ctrl+Z/Y, 한글 IME·숫자 입력. 텍스트 입력 중 Ctrl+Z는 입력칸에만 적용되고,
  후보/잠금 상태에서는 명령을 막은 이유가 표시된다.

### 4.9 Windows 소스 빌드의 손실 DNG (roadmap_121 B1)

개발 빌드에 libjpeg를 넣어 손실 압축 DNG가 풀리는지 본다([ADR-0120](../adr/ADR-0120-소스-컴파일-경로의-vendor-libjpeg-연결.md)).
v1 오너 시험 패키지(`package-studio.ps1`)는 이 설치본이 있어도 libjpeg를 끄므로 **패키지 결과에는 영향이 없다.**
Visual Studio Installer의 "C++ CMake tools for Windows" 구성 요소(또는 별도 cmake)가 필요하다.

```powershell
# 1) libjpeg-turbo 3.1.2를 vendor\libjpeg-install 에 정적 빌드한다 (관리자 권한 불필요)
powershell -ExecutionPolicy Bypass -File scripts\build-libjpeg.ps1
if ($LASTEXITCODE -ne 0) { throw 'libjpeg 빌드 실패' }

# 2) 코퍼스를 받는다 (이미 있으면 건너뛴다). Adobe_5D3_lossy.DNG가 있어야 실제 해독을 확인한다.
powershell -ExecutionPolicy Bypass -File scripts\fetch-corpus.ps1

# 3) 빌드 경고에 "libjpeg 켬"이 보여야 한다. 손실 DNG 해독과 코퍼스 전체를 검사한다.
cargo test --locked -p photo-raw --features libraw --test corpus -- --nocapture 2>&1 | Tee-Object libjpeg-corpus.log
Select-String -Path libjpeg-corpus.log -Pattern 'libjpeg 켬|libjpeg 끔|test result|참고:'
```

- [ ] 빌드 경고에 `libjpeg 켬`이 있고 링크 오류(특히 `LNK2038 RuntimeLibrary`)가 없다.
- [ ] `lossy_dng_decodes_when_libjpeg_is_linked ... ok`이며 `참고: libjpeg 미포함 빌드` 문구가 **없다.**
- [ ] `cargo run --release -p studio --features libraw`로 코퍼스 폴더를 가져와 `Adobe_5D3_lossy.DNG`가 등록되고
  사진이 정상 색으로 열린다(검은 타일·줄무늬 없음).
- [ ] (선택) `vendor\libjpeg-install` 폴더 이름을 잠시 바꾸고 3)을 다시 실행하면 `libjpeg 끔`과 `참고:` 문구가 나오고
  검사는 통과한다(거부 경로). 확인 후 이름을 되돌린다.

실패하면 `vendor\build\libjpeg-*-windows.log`와 `libjpeg-corpus.log`를 남긴다.

## 5. 결과 기록

- [결과 양식](release-owner-results.md)의 항목(커밋·환경·단계·기대/실제)을 쓰고 제목에 절 번호(예: `4.4 래스터`)를 붙인다.
- 통과·실패·미실행을 구분한다. 실행하지 않은 항목은 비워 두고 통과로 적지 않는다.
- 결과를 개발 세션에 전달하면 개발 측이 Linux 결과와 분리해 기록하고, 결함은 재현·수정한 뒤 해당 절의 재확인을 요청한다.
- 모든 절이 판정되면 [OWNER-ACTIONS G](../OWNER-ACTIONS.md#g-후속-개발선-로드맵107120-windows-확인)의 체크박스를 채운다.
