# Windows 베타 준비 · 오너 로컬 시험 안내

> 2026-09-19 갱신: [v1 범위](../product/v1-scope.md)는 고정했으며 외부 출시는 미준비다.
> 현재 실행 순서와 완료 기준은 [R1~R6·Windows W1~W6](../product/v1-release-criteria.md)를 따른다.
> 아래 기존 O4/O5/O6 절차는 세부 실행 자료이며 로드맵100까지의 전체 판정을 대신하지 않는다.

2026-09-06 · 로드맵 05/06. 외부 배포/정식 출시 판정은 아직 아니다.
Linux 개발 검증은 [별도 근거](../validation/beta-readiness.md)에 기록한다.

## 빌드와 오너 시험 ZIP

Windows 10/11 x64, Rust/MSVC C++ 도구와 GPU 드라이버를 준비한다.
기존 [설치·실행 안내](run-studio.md)의 전제를 따른다. 패키징 도구에는 Python 3.11 이상과
해당 Rust의 rust-docs가 필요하다. PowerShell에서 저장소 루트 기준:

```powershell
git pull --ff-only
python --version
rustup component add rust-docs
powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
powershell -ExecutionPolicy Bypass -File scripts\package-studio.ps1
```

깨끗한 Git 트리에서 `--locked --release --target x86_64-pc-windows-msvc`로 빌드한다.
완료 시 `target\packages\studio-owner-<커밋>-<시각>.zip`과 화면의 SHA256을 보관한다.
이미 있는 ZIP을 덮지 않는다. ZIP을 새 폴더에 풀고 PowerShell에서 실행한다:

```powershell
.\studio.exe --version
$env:WGPU_BACKEND = 'dx12'
.\studio.exe
```

`manifest.json`은 실행본 식별과 포함 파일별 SHA256/크기를 담는다. `sources`에는 고정
LibRaw 원본 tarball·CDDL·COPYRIGHT, `docs`에는 고지 초안과 사용 안내가 있다.
`notices`에는 실제 Windows 빌드와 연결한 전이 의존성 고지·원본 archive·Rust 고지를
담고 소스/실행본 해시를 대조한다. 실제 Windows 결과와 법률 판정은 별도이므로 외부
배포 완료물로 보지 않는다. 검증된 버전별 설치와 복귀는 [설치 안내](update-rollback.md)를 따른다. [기존 오너 작업 #5·#6](../OWNER-ACTIONS.md)을 유지한다.

## 첫 작업

1. 상단 ‘＋ 가져오기’로 RAW 폴더를 선택한다. 단일 사진은 ‘파일 → RAW 열기…’ 또는
   탐색기에서 파일을 끌어 놓는다. 검색 결과가 없으면 검색 조건을 지우고 다시 검색한다.
2. 사진을 열어 WB·노출·톤을 조절하고 히스토그램을 확인한다. 화면 맞춤/100%와
   자르기·수평을 사용한다. 현상 도구줄의 ‘복사’ 뒤 라이브러리에서 대상을 선택한다.
3. 저장 후 다른 사진으로 이동한다. 이동/종료는 미저장 편집을 먼저 커밋한다.
4. 현재 사진 또는 현재 페이지의 선택 사진을 JPEG/PNG/16-bit TIFF로 출력한다. 접미사를 바꾸면
   기존 출력과 이름 충돌을 피할 수 있다. 충돌 파일은 덮지 않으며 실패만 재시도할 수 있다.
5. 정상 종료·재실행 후 마지막 저장 상태를 확인한다. undo/redo 이력은 세션에만 남는다.

Tab/Shift+Tab으로 버튼·입력칸을 탐색하고 Enter/Space로 버튼을 실행한다.
전역 키는 Ctrl+O 열기, Ctrl+S 저장, Ctrl+E 현재 사진 출력, Ctrl+Z 취소,
Ctrl+Y/Ctrl+Shift+Z 다시 실행, Ctrl+Shift+L 라이브러리다. 입력칸·열린 대화상자·
작업 잠금 중에는 전역 키를 적용하지 않는다. 최소 창 크기는 논리 800×600이다. 현상 중 좌우 키로 현재 페이지의 이전/다음 사진을 연다.
작업 중 ‘작업 취소’/‘출력 취소’를 사용할 수 있으며 개별 디코딩/인코딩이 끝날
때까지 취소 완료가 지연될 수 있다. 취소 요청과 완료 결과는 구분한다.

## 진단과 재현 기록

상단 오른쪽 ‘정보’에서 버전·소스 커밋·실제 GPU/백엔드·현재 카탈로그·실행 경로를
확인한다. 기록 미리보기를 펼쳐 내용을 검토하고 ‘진단 기록을 새 파일로 저장’을 누른다.
같은 파일은 덮지 않으므로 저장 실패 시 새 파일명을 지정한다.

최근 200건의 상태·오류·작업 결과와 세션 경과 시간이 저장된다. 메시지당 4096문자이며
생략/잘림을 표시한다. 경로·파일명·카메라 정보가 메시지에 포함될 수 있다. 사진 픽셀·
RAW·EXIF 전체·환경 변수 전체는 수집하지 않는다. 자동 저장이나 전송은 없다.
외부에 공유할 때 개인 정보가 필요한지 직접 검토한다. 저장하지 않은 기록은 앱 종료나
충돌 후 복구되지 않는다. 창 생성 이전 실패는 PowerShell 출력으로 확인한다.

재현 메모에는 실행 단계, 기대/실제 결과, Windows/GPU 드라이버/DPI, 사진 수와
캐시 상태를 적는다. 엔진 시간과 화면 입력→표시 시간을 혼동하지 않는다.

## 저장·복구

기본 카탈로그는 `%LOCALAPPDATA%\photo-editor-dev1\catalog.sqlite`다.
실제 사용 중인 경로는 앱 정보에서 확인한다. 원본 사진을 이동하기 전 ‘원본 연결 확인’으로
내용 증거를 확보한다. 미연결 원본은 같은 내용의 파일을 ‘재연결’하며 이름만으로 연결하지 않는다.

라이브러리의 ‘카탈로그 백업’으로 새 파일을 저장한다. ‘백업 복원’은 검사된 백업을 새
경로에 공개하고 그 카탈로그를 연다. 다음 실행도 복원 DB를 쓰려면 명시한다:

```powershell
.\studio.exe --catalog 'D:\사진 백업\catalog-restored.sqlite'
```

XMP 충돌은 ‘XMP 검토’에서 카탈로그/외부 상태를 확인하고 선택한다. 이전 편집과
외부 원문은 DB 복구 이력에 보존한다. 저장 오류가 있으면 현재 편집을 유지하고
진단을 저장한다. 임의로 DB/WAL 파일을 삭제하지 않는다. 자세한 장애 시나리오는
[라이브러리 오너 절차](library-owner-validation.md)를 따른다.

## 현재 지원 경계와 확인할 항목

- RAW 지원은 [실제 코퍼스](../validation/camera-matrix.md)의 범위다. Nikon Z8/Z9 HE
  센서 현상은 불가하며 Canon R5 Mark II 임베디드 프리뷰 경로에는 제약이 있다.
- Sony α7 IV는 카메라 색감 맞추기로 많은 사진의 어두움이 개선됐다는 오너 확인이 있다.
  촬영 원본부터 밝은 사진은 적용 후 과도하게 밝아지는 문제가 남아 장기 과제로 추적한다.
  전체 색 정확도 통과는 아니며 E2c 기준값과 Windows 성능 수치도 별도 대기다.
- JPEG/PNG와16-bit RGB TIFF(sRGB ICC)를 제공하며 원본 EXIF/GPS를 복사하지 않는다. 선택/출력은 현재 페이지
  최대 100사진이다. 출력 축소는 선형 sRGB 면적 평균이다.
- 출력은 최종 크기·형식·디테일 타일의 논리 예산에 따라 거부할 수 있다. 07에서 축소 경로의
  메모리를 개선했지만 센서/원본 버퍼 비용은 남는다. 전체 RSS/VRAM 보장이 아니다.
  [출력 근거](../validation/large-export-ui.md), [TIFF](../validation/tiff-export.md), [현재 디테일 예산](../validation/detail-pipeline.md).
- 자동 설치 프로그램·자동 업데이트·서명·상시 충돌 로그·재실행 출력 큐 재개는 제공하지 않는다.

오너 검증 O5-1: ZIP 생성·새 폴더 실행·버전/manifest 대조·D3D12 환경 표시.
O5-2: 손상 RAW·출력 충돌·부분 성공·취소 뒤 진단 파일에서 결과 유지 확인.
O5-3: 입력칸 Ctrl+Z·대화상자 단축키 차단·키 길게 누르기·Tab/Shift+Tab·최소 창·고 DPI.
O5-4: [기본 작업 절차](editing-owner-validation.md)를 여러 번 반복하고 종료/재실행,
RAM/VRAM·입력 응답성 확인. Windows 결과는 [오너 작업 #13](../OWNER-ACTIONS.md)에 기록한다.

로드맵 06의 추가 설치·복귀·축소 시험은 [출시 후보 절차](release-candidate.md)의 O6-1~3을 따른다.
