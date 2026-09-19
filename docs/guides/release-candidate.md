# Windows 출시 후보 시험과 지원 범위

> 2026-09-19 갱신: [v1 범위](../product/v1-scope.md)는 고정했으며 외부 출시는 미준비다.
> 현재 실행 순서와 완료 기준은 [R1~R6·Windows W1~W6](../product/v1-release-criteria.md)를 따른다.
> 아래 기존 O4/O5/O6 절차는 세부 실행 자료이며 로드맵100까지의 전체 판정을 대신하지 않는다.

2026-09-19 · 로드맵104에서 DXC 동봉과 고정 파일 검사를 보완했다. 현재 판정은 **외부 출시 미준비**다.
[판정 데이터](../validation/release-results.json)와 [Linux 검증](../validation/release-candidate.md)을
분리한다. 오너 로컬 시험 ZIP을 정식 배포물로 표시하지 않는다.

## 시험 준비

PowerShell에서 저장소를 갱신하고 [베타 실행 안내](beta-guide.md)의 전제를 준비한다.
패키징/설치 도구에는 Python 3.11 이상과 해당 Rust의 rust-docs가 필요하다.

```powershell
git pull --ff-only
python --version
rustup component add rust-docs
powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
powershell -ExecutionPolicy Bypass -File scripts\package-studio.ps1
python scripts\release-readiness.py --validate-only
```

## 로드맵 06 오너 시험

| ID | 실행과 판정 근거 |
|---|---|
| O6-1 | 생성 ZIP을 `package-integrity.py install`로 새 버전 폴더에 설치. 실행본 `--version`과 manifest 커밋, `notices/inventory.json`의 Windows 실제 빌드 모드·피처·실행본 해시 대조. 중복 설치/변조 ZIP을 거부하고 기존 버전이 보존되는지 확인. D3D12 실행·MSVC 런타임 필요 여부 기록 |
| O6-2 | [업데이트·복귀 절차](update-rollback.md)대로 백업 복사본을 새 앱으로 열고 저장/출력/종료. 이전 실행본과 이행 전 백업의 새 복사본으로 복귀. 두 DB·원본·XMP 상태를 구분해 기록 |
| O6-3 | 가는 무늬·사선·밝은 경계가 있는 사진을 원본 크기와 긴 변 320/1600으로 JPEG/PNG 출력. 무늬 소실·경계·치수·색을 비교하고 출력 취소/재시작과 반복 시간·RAM/VRAM을 기록 |

```powershell
python scripts\package-integrity.py install 'D:\패키지\studio-owner-커밋-시각.zip' --versions "$env:LOCALAPPDATA\photo-editor-dev1-app\versions"
& 'C:\설치된 버전 폴더\studio.exe' --version
$env:WGPU_BACKEND = 'dx12'
& 'C:\설치된 버전 폴더\studio.exe' --catalog 'D:\시험\catalog-test.sqlite'
```

O6-1의 해시는 손상/누락 검사이며 발행자 서명이 아니다. 복귀는 DB 자동 다운그레이드가
아니다. [결과 양식](release-owner-results.md)에 커밋·환경·실행 단계·기대/실제 결과를 남긴다.
기존 F1~F10·O4·O5·C1 미판정은 새 시험으로 자동 통과되지 않는다.

## 현재 지원과 미해결 항목

- RAW는 [검증 코퍼스](../validation/camera-matrix.md) 범위에서 설명한다. Nikon HE,
  손실/부동소수 DNG 등은 경로별 제한이 있으며 Windows 소스 빌드의 기능은 별도 확인한다.
- Sony 촬영 원본부터 밝은 사진의 ‘카메라 색감 맞추기’ 과도한 밝기는 미해결이다.
  문제 사진의 RAW·보정 값이 확보되면 조사한다. 이번 출력 축소 변경의 해결 대상은 아니다.
- 축소 JPEG/PNG는 선형 sRGB 면적 평균이다. 최종 크기를 반영한 논리 출력 작업 예산 768MiB 제한, 현재 페이지
  100사진 출력, 세션 한정 undo·진단, 출력 큐 재실행 자동 복원 미지원은 유지한다.
- Windows 전체 UI/DPI·장시간/5만 장·저사양 GPU는 미판정이다. Linux 검사는 실기 판정을
  대신하지 않는다. OS 지원 확대·제품명·XMP URI·가격·지원 채널/SLA는 오너 결정 대기다.
- 검증된 수동 설치/복귀를 v1 기본으로 두고 자동 설치 프로그램/자동 업데이트는 후속으로 둔다.
  서명 필요성·배포 채널은 오너70에서 결정한다. LibRaw 공개 소스 경로·법률 검토는 출시 전 미완료 조건이다.

보고에는 앱의 ‘진단 기록을 새 파일로 저장’ 결과를 선택적으로 첨부하고 공유 전 개인
경로를 확인한다. 데이터 손실/기본 기능 중단은 P0/P1로 우선 처리한다. 지원 연락처나
응답 기한은 아직 공표하지 않았다. [오너 작업](../OWNER-ACTIONS.md)에서 누적 관리한다.

## 로드맵104의 새 폴더 DXC 검사

ZIP에는 `gpu-runtime/dxc-1.8.2505.1/`의 DLL·고지·출처가 들어간다.
패키징 최초 실행은 고정 공식 ZIP을 내려받는다. 오프라인에서는
`-DxcArchive "D:\패키지\dxc_2025_07_14.zip"`을 지정한다. 다른 버전/변조 ZIP은 거부한다.
설치본은 `$env:WGPU_DX12_COMPILER = "dxc"`로 새 폴더에서 실행하고
앱 정보/로그의 Dx12·DynamicDxc를 확인한다. `package-integrity.py verify`는
실행본/Lock/고지뿐 아니라 DXC7개 파일의 고정 해시를 대조한다.
[W6](v1-owner-validation.md) 성공 전에는 PACKAGE-DXC를 verified-windows로 승격하지 않는다.
