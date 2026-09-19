# 타깃별 고지 수집과 패키지 대조

2026-09-06 · 06-B 도구 구현·Linux 계획 목록 수집 완료. Windows 실물 대조·법률 판정 별도.

`collect-notices.py`는 studio의 일반/빌드 의존성 경로를 따르고 dev-only 경로는 제외한다.
Cargo가 워크스페이스에서 해석한 피처는 보수적 상위 집합일 수 있다. 실제 빌드 JSON을
함께 주면 관측된 패키지/피처도 보존하고 성공한 Windows release·LibRaw 실행본을 확인한다.
계획 목록과 관측 빌드는 `inventory.json`의 mode로 구분한다.

06 당시 Linux에서 해석한 Windows 대상은 162개(workspace 5개 + 외부 157개)였다. 원본 `.crate`
157개는 합계 37,273,111바이트이며 Cargo.lock checksum을 대조해 함께 제공한다.
루트·중첩 고지, 폰트 OFL/UFL/Hack/emoji 고지와 Rust 라이브러리 저작권·라이선스를
따로 수집한다. bundled SQLite 등 소스 헤더의 고지는 원본 archive에서 보존한다.
이는 원문 수집 범위이며 패키지 안의 모든 코드가 실행본에 링크됐다는 뜻은 아니다.

08의 UI 설정 직렬화에 serde/serde_json을 직접 연결하고 itoa/serde_json/zmij가 잠금 파일에
추가되었다. 2026-09-06 Linux의 Windows 대상 재수집은 외부 **160개**, `resolved-plan-only`로
통과했다. 새 세 패키지의 원본 archive/checksum·고지도 수집했다. 실제 Windows 실행본의
관측 링크/피처나 법률 판정은 아니다. 상세 [08 검증](../validation/workspace-resume.md).

크레이트 archive에 빠진 egui 계열 등 16개 패키지의 루트 원문은
[보완 목록](notice-supplements.json)의 정확한 VCS 커밋·원문 URL·SHA256으로 보존한다.
`upstream/` 원문은 Git의 줄바꿈 변환에서 제외하여 Windows에서도 해시가 같다.
hexf-parse는 CC0-1.0 선언은 있지만 업스트림에 전체 원문이 없다. 공식 CC0 웹 문서를
확인했으며 로컬 다운로드가 HTTP 403으로 막혀 고정된 SPDX 원문을 수집했다. 출처와
대체 이유를 보완 목록에 남겼다. 원문 수집을 저작권자·법률 검토 완료로 확대하지 않는다.

Windows 담당자는 저장소 루트의 PowerShell에서:

```powershell
python --version
rustup component add rust-docs
powershell -ExecutionPolicy Bypass -File scripts\package-studio.ps1
```

패키징은 고정 LibRaw 소스 준비→실제 Windows release JSON→타깃 metadata→고지/원본
수집→manifest→무결성 검사→ZIP 순서로 수행한다. `notices/`에 inventory와 모든 원문,
`sources/`에 빌드에 사용한 고정 LibRaw tarball·CDDL·COPYRIGHT가 포함된다.
의존성 추가/버전 변경으로 고지가 빠지면 패키징은 실패하며 출처를 확인해 보완한다.

Linux 조사 명령(실제 Windows 빌드/배포 판정이 아님):

```bash
cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc --features studio/libraw > target/windows-metadata.json
python3 scripts/collect-notices.py --metadata target/windows-metadata.json --output target/windows-notices
```

실제 Windows PE 실행·MSVC/시스템 런타임·활성 native 기능과 고지 대조, LibRaw 소스
공개 경로와 상용 법률 검토는 여전히 오너 작업이다. [설계 결정](../adr/ADR-0030-출시-근거와-검증된-버전-폴더.md).

## 로드맵 29 추가 확인 (2026-09-10)

Linux에서 Windows 대상 metadata를 다시 해석한 계획 고지는 외부 **162개**다.
TIFF 추가분 `tiff 0.11.3`(MIT), `quick-error 2.0.1`(MIT/Apache-2.0 선택)의
원문 LICENSE와 `.crate` checksum을 기존 수집기로 확인했다. 기존 06의 157개는 당시 기록이다.
근거: `target/task-timing/roadmap29/windows-notices/inventory.json`.
고정 sRGB 프로파일은 [생성 출처](../../apps/studio/assets/README.md)를 따르며 자유 사용
copyright 태그를 포함한다. 실제 Windows 패키지·법률 검토 완료를 뜻하지 않는다.

## 로드맵104 현재 구성 대조 (2026-09-19)

현재 Cargo.lock의 Windows 계획 고지 **162개**를 원본 archive/checksum과 다시 수집했다.
`target/task-timing/roadmap102-105/notices-plan/inventory.json`, mode=`resolved-plan-only`.
실제 Windows 빌드 관측값은 아니다. DXC1.8.2505.1은 Cargo 밖의 런타임으로 별도
`gpu-runtime/`에 DLL2개·LICENSE3개·ReleaseNotes·SOURCE를 동봉하고 고정 ZIP/파일
해시로 대조한다. [ADR0096](../adr/ADR-0096-오너-시험-패키지의-고정-DXC-동봉.md).
공개 소스 경로·실행본 전체 고지 대조·법률 검토는 여전히 오너5/6/14/70 미완료다.
