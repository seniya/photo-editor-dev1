# 오너 조치 목록 (Owner Actions)

> 갱신: 2026-09-27 · 개발 Linux / 오너 테스트 Windows · 상위: [STATUS](STATUS.md)
>
> 이 문서는 개발 에이전트가 할 수 없어 **오너가 직접 해야 하는 미완료 조치만** 모은다.
> Windows 실기 검증, 외부 자료·장치 확보, 제품·배포·법률 결정이 대상이다.
> 끝난 항목은 맨 아래 표에 한 줄로만 남긴다. 괄호 안 번호는 정리 전 문서의 항목 번호다
> (정리 전 전체 이력은 `git show dd864b4:docs/OWNER-ACTIONS.md`).

## 완료 처리 방법

1. 항목의 완료 기준에 맞는 결과(실행 커밋·환경·기대/실제·자료 출처)를 남긴다. Windows 결과는
   [결과 양식](guides/release-owner-results.md)을 쓰고, 개발 세션에 "OWNER-ACTIONS 갱신됨"이라고 알린다.
2. 개발 측이 근거를 확인한 뒤 체크박스를 채우고 항목을 아래 "완료·종결된 항목" 표로 옮긴다.
3. 통과 보고·수치 확보·기능 구현·사용자 검증은 서로 다르다. 증거가 없는 부분은 함께 완료 처리하지 않으며,
   Linux 검사 결과로 Windows 체크를 채우지 않는다. CI(GitHub Actions 등)는 쓰지 않는다.

## 미완료 항목 요약

| 우선순위 | 항목 | 막고 있는 것 |
|---|---|---|
| 1 | [A. v1 Windows 통합 검사 W1~W6](#a-v1-windows-통합-검사-w1w6) (기존 #4, #10, #12~#69, #71) | v1 출시 조건 R2~R6 판정 |
| 1 | [B. v1 출시 정책과 통합 판정](#b-v1-출시-정책과-통합-판정-기존-70) (기존 #70, #14 정책) | 출시 Go/No-Go, 지원 표·배포 방식 |
| 1 | [C. E2c 기준값 — #9 SpyderCHECKR 공식 기준값 확보](#c-e2c-기준값--9-spydercheckr-공식-기준값-확보) | 유채색 ΔE 판정(E2c), 108 D~F |
| 2 | [D. LibRaw 소스 공개 호스팅](#d-libraw-소스-공개-호스팅-기존-5) (기존 #5) | 첫 배포(베타 포함), CDDL 3.1 이행 |
| 2 | [E. 상용 배포 전 변호사 검토](#e-상용-배포-전-변호사-검토-기존-6) (기존 #6) | 유료 판매·상용 출시 |
| 2 | [F. Nikon HE 대응 방침 결정](#f-nikon-he-대응-방침-결정-기존-7) (기존 #7) | Nikon Z8/Z9 지원 범위 공표 |
| 3 | [G. 통합 dev 추가 기능 Windows 확인](#followup-windows) (기존 #73~#77, #72의 110~114 판정) | 통합 `dev` 추가 기능의 Windows 판정 |
| 3 | [H. 실제 표본·장치 자료](#h-실제-표본장치-자료-기존-72-3) (기존 #72, #3, #10의 Sony 밝은 표본) | 108 Sony 수정, 109/113 확대 지원, 114 AI 평가 |
| 1 | [I. Lightroom 격차 보고서 기반 방향 결정](#i-lightroom-격차-보고서-기반-방향-결정) | 보고서 A~F 단계 착수, 편집 형식 확장 |
| 3 | [J. 렌즈 프로필 데이터 라이선스 결정](#j-렌즈-프로필-데이터-라이선스-결정-roadmap_131-e9) | lensfun 자료 기본 포함(번들) 여부만. 사용자 지정 폴더 방식은 구현됨(G8) |
| 보류 | [#8 Tauri 전제 패키지와 디스플레이 세션](#8-tauri-전제-패키지와-디스플레이-세션-보류) | 없음 — Tauri 도입 결정 시에만 재개 |

v1 기능은 로드맵100 기준으로 고정했다. 손실 DNG·내장 GPU·Tauri·5만 장 전체 성능은 v1 지원 확대에서
제외해 후속으로 둔다([v1 출시 조건](product/v1-release-criteria.md)).

---

## A. v1 Windows 통합 검사 W1~W6

- [ ] W1 시작·첫 작업 · [ ] W2 보존·실패·복구 · [ ] W3 편집·정밀·출력
- [ ] W4 입력·배율 · [ ] W5 성능·품질(C1 수치 포함) · [ ] W6 배포·복귀

**왜:** 로드맵03~106의 Windows 확인(기존 #10, #12~#69, #71)을 한 번의 후보 실행으로 판정하기 위해
[출시 조건의 W1~W6](product/v1-release-criteria.md#windows-통합-시나리오와-기존-오너-항목-매핑)으로 통합했다.
기존 번호 ↔ W 묶음 매핑은 그 표에 있다. 개별 항목을 따로 실행하지 않는다.

**할 일:** [W1~W6 PowerShell 통합 절차](guides/v1-owner-validation.md)를 순서대로 수행하고
[결과 양식](guides/release-owner-results.md)으로 기록한다. 후보 commit/`studio.exe` SHA256을 먼저 고정한다.
로드맵106 UI 시각 정제(기존 #71: 중성 패널·탭·히스토그램 가독성, 800×600·DPI 100/150/200% 잘림)는 W1/W4에서 함께 본다.
최근 `dev`에도 반영된 아이콘·썸네일 중앙 배치·사진 목록 휠 이동·통합 상단 줄과 창 조작은
[공통 입력·배율 절차](guides/followup-owner-validation.md#48-공통-입력배율)를 W4에 함께 기록한다. 모든 확인은 `dev`에서 진행한다.
저장 실패/충돌 사진의 쉬운 저장 문구와 마우스 도움말도 W1/W4에서 확인한다
([PowerShell 실행·확인](state/20260927_101436.md#windows-오너-확인)). Linux 관련 테스트는 통과했고 Windows 표시는 미확인이다.

W5의 C1 엔진 수치(기존 #4)는 백엔드를 반드시 고정해 잰다. Windows 자동 선택이 Vulkan을 잡는 경우가 있다.

```powershell
cargo build -p develop --features libraw --release

# D3D12 — 출시 환경. 이것이 판정의 근거다.
$env:WGPU_BACKEND = "dx12"
.\target\release\develop.exe --synthetic 8660x5784 --max-width 1600 --bench 50

# Vulkan — 같은 기계의 비교값. 백엔드 편차(R3)를 수치로 남긴다.
$env:WGPU_BACKEND = "vulkan"
.\target\release\develop.exe --synthetic 8660x5784 --max-width 1600 --bench 50

Remove-Item Env:\WGPU_BACKEND
```

출력의 `GPU` 줄에 `Dx12`가 찍혔는지 먼저 보고, `GPU`·`게이트 판정` 줄과 CPU/GPU/RAM/OS/드라이버를 그대로 남긴다.
60MP급은 `9520x6336`을 함께 잰다.

**완료 기준:** W1~W6 각 묶음의 하위 시나리오가 모두 판정되고, `release-results.json`(schema2)에 후보 commit·SHA256·
W1~W6 coverage가 연결된다. 미판정이 남은 묶음의 R 조건은 미완료다.

**참고:** 2026-09-19 시작 장애는 해소 확인됨(아래 완료 표). 기존 #40의 XMP 클릭 재현은 W1/W2에서 확인하며
과거 로그를 다시 요청하지 않는다. 시작 문제 재현 시 [Dx12 시작 안내](guides/dx12-startup.md#2026-09-19-양쪽-백엔드-시작-장애).

### 로드맵 03에서 이관한 검증

로드맵03의 F1~F10 기준(기존 #10)은 [판정 데이터](validation/release-results.json)가 이 절을 근거로 참조한다.
실행은 W1/W2/W5에서 하고, 수치 기준은 [저장 계약](design/catalog-storage.md)과 출시 조건을 그대로 쓴다.

| ID | 검증 기준 | 실행 묶음 |
|---|---|---|
| F1 / F3 | 사진 1만 장 등록 / 1만 행 복합 질의 p95 < 100ms | W5 |
| F2 | 실제 썸네일 그리드 UI 프레임 p95 < 16ms (임포트·업로드 동시) | W5 |
| F4 / F5 | 별점·플래그·라벨 저장·필터 / 그리드→현상→저장→복귀 | W1 |
| F6 / F7 | 원본 이동·삭제·외부 수정·디스크 분리 / 종료·중단 후 복원 | W2 |
| F8 / F9 | RAM·VRAM·디스크 캐시·동시 작업 상한 / 첫 표시·입력·취소 반응성 | W5 |
| F10 | 기존 XMP 보존과 충돌의 명시적 처리 | W2 |

F2와 데이터 보존(F6/F7/F10)은 필수다. 결과를 본 뒤 기준을 임의로 낮추지 않는다.

---

## B. v1 출시 정책과 통합 판정 (기존 #70)

**왜:** R5/R6은 실제 패키지와 오너 결정 없이 통과할 수 없다. 개발 측은 선택지·패키지·근거를 준비했다.

**할 일** ([정책 선택 자료](product/v1-distribution-policy.md), [No-Go 대조](validation/v1-release-review.md)):

- [ ] 최종 제품명·XMP 네임스페이스 URI와 기존 자료의 호환 방침 확정 (`branding`).
- [ ] 가격/판매 여부·구매 버전 사용 권리·업데이트 범위·지원 채널/연락처 확정 (`branding`).
- [ ] 검증된 Windows OS 빌드/GPU/드라이버·RAW 형식과 제외 목록(Nikon HE 등, F 항목) 공표 (`support`).
- [ ] Sony Lossless L 품질 확인 뒤 M/S를 v1 정식 지원에서 제외할지 결정 (기존 #10의 조건부 정책 후보,
  [판단 조건](research/darktable-camera-rendering.md#9-오너가-제안한-v1-지원-범위-축소-후보)).
- [ ] 배포 채널·수동 설치/복귀 방식·서명 필요성 확정, 실제 패키지의 W6 판정 (`O5-1`, `O6-1/2`).
  새 ZIP/새 설치 폴더에서 Dx12/DynamicDxc 창·기본 작업을 확인해 `PACKAGE-DXC` 재검증 근거를 남긴다.
- [ ] 실제 고지/소스 제공 경로·외부 법률 검토 결과 연결 (`notices/source/legal`, D·E 항목).
- [ ] W1~W6 근거·신규 사용자 첫 작업 판정, 잔여 P2/P3의 공개/우회/수용 결정 후 출시 Go/No-Go 기록.

**완료 기준:** 위 결정이 [판정 데이터](validation/release-results.json)의 오너 결정·후보 기록에 연결되고
`python scripts\release-readiness.py --validate-only`가 기록 오류 없이 통과한다(검사기는 승인을 대신하지 않는다).

**막는 것:** v1 외부 출시. 115 설치/업데이트의 실배포 키·채널·NSIS 런타임 고지도 이 결정에 연결된다.

---

## C. E2c 기준값 — #9 SpyderCHECKR 공식 기준값 확보

- [ ] 완료 (완료일: ______) · 기준값 출처: ______

**왜:** 유채색 정확도(E2c, 평균 CIE76 ΔE*ab < 3)는 패치별 **공식 기준값**이 있어야 판정된다. 추측한 값은
하네스를 무의미하게 만들므로 비워 두었다. 중성 축·계조(E2a/E2b)는 통과했지만 유채색을 대신하지 않는다.

**할 일:** Datacolor의 기준값 파일·제품 문서 수치·차트 개별 캘리브레이션 데이터 중 하나를 확보하고,
차트의 정확한 모델명·세대(코퍼스 촬영본: `SpyderCHECKR`/`FadeCheckr` 표시, A~H × 1~6 = 48패치)와
백색점·조명/촬영 조건·이용 조건을 함께 알린다. 파일은 `assets/charts/spydercheckr48.reference.toml`에 넣는다.

```toml
# 출처를 반드시 적는다. 근거 없는 기준값은 쓰지 않는다.
source = "Datacolor SpyderCHECKR 공식 기준값 (문서/URL/버전)"
illuminant = "D50"   # 또는 D65 — 기준값이 어느 백색점 기준인지

[[patch]]
id = "A1"
lab = [43.1, 25.5, 12.4]   # L*, a*, b*
```

```powershell
cargo run -p colorcheck --release -- "현상된.png" --chart assets/charts/canon_5d4_spydercheckr48.toml --reference assets/charts/spydercheckr48.reference.toml
```

**완료 기준:** 모델·출처가 확인된 기준값으로 `유채색 ΔE*ab` 절의 비교 패치 수·백색점·결과를 기록한다.
출력이 나온 것과 E2c 목표 통과는 구분한다. 끝내 못 구하면 실물 측색 등 대안을 검토하고 E2c는 blocked로 유지한다.

**막는 것:** R4 색 판정, 로드맵108 D~F(Sony 밝기 수정의 품질 판정), 111의 새 작업 색공간 판정.
근거: [색 정확도 검증](validation/color-accuracy.md).

---

## D. LibRaw 소스 공개 호스팅 (기존 #5)

- [ ] 완료 (완료일: ______) · 호스팅 URL: ______

**왜:** LibRaw를 CDDL-1.0으로 쓰며([ADR-0003](adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)), 제3.1조는 실행 형태 배포 시
**LibRaw 소스**의 입수 방법 제공을 요구한다(우리 앱 소스가 아니다).

**할 일:** 제품이 판매되는 동안 영구·공개 접근 가능한 위치(웹 정적 경로, GitHub 릴리스 첨부, S3 등)에 올린다.

```
LibRaw-0.22.2.tar.gz
SHA256: de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa
```

CDDL-1.0 라이선스 사본, (수정했다면) 패치도 함께 둔다. 버전을 올릴 때마다 그 버전의 소스도 보존한다.

**완료 기준:** URL을 알려 주면 [제3자 고지](legal/third-party-notices.md)와 패키지 고지에 연결한다.
**막는 것:** 첫 배포(베타 포함), B의 `source` 결정.

---

## E. 상용 배포 전 변호사 검토 (기존 #6)

- [ ] 완료 (완료일: ______)

**왜:** ADR-0003은 CDDL 원문을 읽고 내린 엔지니어링 판단이며 법률 자문이 아니다.

**할 일:** [ADR-0003](adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)과 [제3자 고지](legal/third-party-notices.md)를 제출해 검토받는다.

| 항목 | 왜 |
|---|---|
| EULA 문구와 CDDL 3.4·3.5의 정합성 | 약관이 수령자의 Source Code 권리를 제한하면 안 된다 |
| 소스 제공 방식(D 항목)의 적법성 | "reasonable manner"의 해석 |
| 보증 관련 문구 | LibRaw 측이 보증하는 것처럼 오인시키면 안 된다 (CDDL 3.4) |
| 서드파티 고지의 완전성 | dcraw, DCB/FBDD, X3F, Adobe DNG SDK 표시 의무 |

**완료 기준:** 검토 결과·수정 요구를 받아 고지/EULA에 반영하고 B의 `legal`에 연결한다.
**막는 것:** 유료 판매 개시(필수), 외부 출시.

---

## F. Nikon HE 대응 방침 결정 (기존 #7)

- [ ] 완료 (완료일: ______) · 선택한 안: ______

**왜:** LibRaw 0.22.2는 Nikon HE/HE* 압축을 해독하지 못한다(파일 열기·그리드는 되지만 현상 불가).
로드맵113의 고정 Rawler 비교에서도 채택하지 않았다.

| 안 | 내용 | 비용 | 판단에 필요한 것 |
|---|---|---|---|
| A | HE 미지원 명시, 무손실 압축 촬영 안내 | 없음 | 타겟 사용자층의 HE 사용 비율 |
| B | rawler 실험적 HE 지원을 대안 백엔드로 채택 | 중간 | 실제 동작 검증 + **LGPL-2.1 라이선스 재검토** |
| C | intoPIX TicoRAW 상용 라이선스 취득 | 높음 (견적 필요) | 라이선스 비용 |
| D | 후속으로 유예, 우선 무손실만 지원 | 없음 | — |

**할 일:** 안을 고르고, A/D면 제품 소개의 Nikon 지원 범위 표현을, C면 견적 문의 여부를 정한다.
B는 ADR-0003의 정적 링크 결론이 그대로 적용되지 않으므로 라이선스 판단이 먼저다.

**완료 기준:** 선택안을 알려 주면 ADR과 지원 표에 기록한다. **막는 것:** Nikon 지원 범위 공표(B의 `support`).

---

<a id="followup-windows"></a>
## G. 통합 dev 추가 기능(로드맵107~122) Windows 확인

- [ ] 영속 이력·사진 간 작업 (기존 #73) · [ ] 색 편집·수동 마스크·마스크 복사 (기존 #74)
- [ ] 래스터 마스크·NR 미리보기 (기존 #75) · [ ] 격자 정리·칠하기 미리보기·렌즈 켬 NR (기존 #76)
- [ ] DJI NR 응답 (기존 #77) · [ ] 개발 설치 EXE·서명 업데이트 staging (기존 #74의 115 연결)
- [ ] 사용자 설치/업그레이드/제거 EXE — 빌드 PC에 NSIS 3.x 설치 후 `scripts\package-studio.ps1 -Installer` (안내서 4.7, ADR-0124)
- [ ] Windows 소스 빌드의 손실 DNG — `scripts\build-libjpeg.ps1` 실행 후 해독 확인(roadmap_121 B1, 안내서 4.9)
- [ ] 라이브러리 소스(가져오기 기록·폴더 트리·컬렉션, DB v9) — 복사 DB로 확인(roadmap_122 L1~L5 완료, 안내서 4.10, ADR-0125·0126)
- [ ] 썸네일 배치·휠 이동 — 가로/세로 사진이 라이브러리 카드와 현상 하단 목록의 중앙에 놓이고 목록 위 휠이 가로로 이동하는지 확인(안내서 4.8)
- [ ] 앱 아이콘 — 새 `studio.exe`의 탐색기 아이콘·작업 표시줄·설치 바로가기에서 그림 확인. 앱 내부 상단은 통합 작업 도구 줄로 변경됨
- [ ] 라이브러리·현상 UI 개선 — 반응형 카드·스크롤·Windows 폴더명·자르기 격자/드래그/수평·저장 후 복귀를 [안내서 4.8.1](guides/followup-owner-validation.md#481-라이브러리현상-ui-개선-roadmap_123)에서 확인(Linux 통과, Windows 미확인)
- [ ] UI 재정비 Windows 확인 — [안내 4.8.2](guides/followup-owner-validation.md#482-사진-작업-흐름-ui-재정비-roadmap_125)의 현재/체크/채택·검색/Solo·직접 도구·두 사진 비교·출력·IME/DPI·작업 완주 측정을 진행한다. 작업 공간 v11 백업/복귀를 먼저 확인한다. [roadmap_131](roadmaps/roadmap_131.md)의 새 골격 판정으로 대체되며 기존 W4/G의 같은 실행본 결과는 재사용한다. Windows 미확인
- [ ] 라이브러리 클릭 분리 — 한 번 클릭 후 라이브러리 유지·더블클릭/Enter 현상 진입·체크 유지·현상 하단 단일 클릭 전환을 Windows에서 확인([기록](state/20260927_141855.md)). Linux 회귀 검사와 별도 판정
- [ ] 보고서 P0 개선 — [안내 4.8.4](guides/followup-owner-validation.md#484-보고서-p0-기본-보정대상비교출력-roadmap_129)의 노출/WB 첫 화면·현재/체크/채택·비교 창·출력 크기/경로를 Windows에서 확인. 신규 사용자3명 대상 이해·1366×768/1920×1080·100/150/200%는 미판정
- [ ] 구도·히스토그램·사전 설정·비교 개선 — [안내 4.8.3](guides/followup-owner-validation.md#483-구도히스토그램사전-설정전후-비교-roadmap_127)의 실사진 자동 수평·결과/출력·전후 보기·Windows 입력/DPI 확인. Windows 미확인
  - 발견성·사용성 기록 시 [Lightroom 비교 HTML](research/lightroom-ui-review.html#owner)의 첫 시작·선별·보정·직접 도구·출력 5개 과제를 함께 참고한다. 기존126/128과 같은 실행 결과는 재사용한다. 보고서만 읽을 때는 PowerShell에서 `Start-Process .\docs\research\lightroom-ui-review.html`로 열며 앱 빌드는 필요 없다.
- [ ] 통합 상단 줄 — 창 이동·두 번 클릭 최대화·최소화/복원·닫기와 가장자리 크기 조절을 Windows에서 확인(안내서 4.8, ADR-0127)

**왜:** 기존 후속 브랜치의 모든 개발된 기능을 `dev`에 통합했다. 추가 기능은 Linux 검증만 되어 있으며
현재 `dev`를 출시 후보로 삼으려면 A(W1~W6)와 함께 이 항목도 확인해야 한다.

**할 일:** [후속 Windows 확인 안내](guides/followup-owner-validation.md)를 따른다. **반드시 복사한 DB나 새 카탈로그를 쓴다.**
현재 `dev` DB v9는 병합 전 v1(v6)·이전 후속 빌드(v7·v8)에서 열리지 않으며, PED9 래스터 편집도 구형 실행본에서 거부된다.

**완료 기준:** 안내서의 시나리오별 기대/실제·실행 커밋·GPU/Dx12 기록. 실패는 재현 정보와 함께 남긴다.

---

## H. 실제 표본·장치 자료 (기존 #72, #3)

**왜:** 로드맵108·109·113·114의 남은 개발은 실제 자료 없이는 진행·판정할 수 없다. 한 번에 모두 요구하지 않으며,
확보된 것부터 연결한다. 자료마다 이용 범위(공개 가능 여부)를 함께 적는다.

- [ ] **Sony 밝은 실패 표본 (108, 기존 #10 보류분):** 촬영 원본부터 밝은데 카메라 색감 맞추기 후 과도하게 밝아지는 RAW,
  대응 카메라 JPEG, 전체 편집 값/곡선, 적용 전후 PNG, 실행 커밋, 압축/L/M/S·촬영 WB. 정상 개선·중간 밝기 비교 표본도.
  [Sony YCC 검증](validation/sony-ycc-color.md#windows-결과와-남은-확인). **막는 것:** 108 밝기 결함 수정.
- [ ] **대형 원본·내장 GPU (109/113, 기존 #3):** 5만 장 실제 RAW, 60MP 실파일, 노트북 iGPU 또는 APU 1종의 Windows 환경,
  드라이버/저장장치·공유 메모리 관측. 측정은 아래 명령(합성 데이터; 60MP 실파일 첫 열기는 별도).
  **막는 것:** 확대 지원 공표(확보 전 공표하지 않음).

  ```powershell
  powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
  cargo build -p develop --features libraw --release
  $env:WGPU_BACKEND = "dx12"
  .\target\release\develop.exe --synthetic 9520x6336 --max-width 1600 --bench 50
  Remove-Item Env:\WGPU_BACKEND
  ```

- [ ] **형식·렌즈 표본 (113):** Nikon HE/HE*/무손실, 손실 DNG(Windows 확인 포함), 렌즈 보정 비교용 정확한
  카메라/렌즈/초점거리/조리개와 차트/실사진. **막는 것:** 자동 렌즈·디코더 지원 확대.
- [ ] **AI 평가 자료 (114):** 튜닝/평가 분리 원본·수동 마스크·수정 시간과 품질 기준 검토. 현재 평가기만 있고 모델은 없다.
  **막는 것:** 114 모델·추론 실험.
- [ ] **재배포·배포 정책 (113~115):** 프로파일/모델 재배포 조건·서명 인증서/키 관리·호스팅/비용·업데이트 정책. B와 연결.

**완료 기준:** 자료 경로·출처·이용 조건이 기록되고 해당 로드맵의 재개 조건에 연결된다. 계획 승인과 실제 품질/출시 승인은 별개다.

---

## I. Lightroom 격차 보고서 기반 방향 결정 — 결정 완료(2026-09-27)

- [x] v1 범위: "Lightroom Classic 기본 작업(A~D)과 같은 조작"을 새 기준으로 삼는다. 출시 판정 도구·저장 계약 유지
- [x] Lightroom 화면 문법·단축키를 기본값으로 채택
- [x] 편집 형식(PED)·DB 이행 허용(매번 자동 백업·구버전 제한·PowerShell 확인 안내)
- [x] XMP에 Lightroom 호환 보정값(`crs:`)을 쓴다

반영: [ADR-0136](adr/ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md), [roadmap_131](roadmaps/roadmap_131.md).
각 단계가 끝나면 이 절 아래에 Windows 시나리오 확인 항목을 추가한다.

- [ ] **A 골격 Windows 확인** — [안내 4.11](guides/followup-owner-validation.md#411-lightroom-골격-a-단축키패널자동-저장한-장-보기-roadmap_131-a1a5)의 모듈 키(G/E/D)·패널 키(Tab/Shift+Tab/F6/F8)·선별 자동 다음·오른쪽 패널 순서·이름 더블클릭 초기화·자동 저장(강제 종료 후 유지)·카탈로그 메뉴를 확인한다. 저장 형식 변경 없음. Linux 통과, Windows 미확인
- [ ] **B 기본 보정 Windows 확인(PED10)** — [안내 4.12](guides/followup-owner-validation.md#412-lightroom-기본-보정-b-basic-패널-전체자동wb흑백xmp-roadmap_131-b1b7)의 시작 전 DB 백업 → Basic 전체 표시·자동 톤·히스토그램 드래그·J·켈빈 WB/스포이트/자동 WB·외관 5종·흑백·출력 일치·XMP `crs:` 값을 확인한다. 새 조절을 쓴 사진은 이전 빌드에서 열리지 않는다. 색상 믹서 밴드 수정으로 기존 HSL 편집의 모습이 바뀐다. Linux 통과, Windows 미확인
- [ ] **C 선별 Windows 확인** — [안내 4.13](guides/followup-owner-validation.md#413-lightroom-선별-c-선택비교선택-보기가져오기-roadmap_131-c1c7)의 선택 규칙(클릭/Ctrl/Shift/화살표)·배지·색 라벨 6~9·즉시 필터·비교 C·선택 보기 N·가져오기 복사/이동·F2·Delete·1,000장 스크롤. 저장 형식 변경 없음. Linux 통과, Windows 미확인
- [ ] **D 반복·비교 Windows 확인(DB v12)** — [안내 4.14](guides/followup-owner-validation.md#414-lightroom-반복비교-d-이력스냅샷가상-사본동기화사전-설정참조-roadmap_131-d1d7)의 시작 전 DB 백업 → 자동 이행 백업 파일 확인 → 전후 `\`·이력 호버/클릭·스냅샷 저장·재시작 유지·왼쪽 사전 설정 양·이전(Ctrl+Alt+V)·동기화 30장·가상 사본 컬러/흑백 출력과 XMP 불변·참조 보기(Shift+R). v12 DB는 이전 빌드에서 열리지 않는다. Linux 통과, Windows 미확인
- [ ] **미룬 B·C 항목 Windows 확인** — [안내 4.15](guides/followup-owner-validation.md#415-미룬-bc-항목-메타데이터jpegtiff90-회전-roadmap_131-c8c7ab8)의 메타데이터 저장·입력 중 단축키 차단·키워드 검색·XMP `dc:`·JPEG/TIFF 가져오기(중립 색 일치, 세로 휴대폰 사진, RAW+JPEG는 RAW만)·90° 회전(자르기 동행, 출력 방향, 마스크·스포이트 좌표). Linux 통과, Windows 미확인
- [ ] **E5~E8 도구 확장 Windows 확인(PED12·PED13)** — [안내 4.17](guides/followup-owner-validation.md#417-lightroom-도구-확장-e5e8-마스크-로컬범위점-제거upright-roadmap_131-e5e8)의 마스크 로컬 Basic(대비·밝은/어두운 영역·부분 대비 등)·범위 마스크(휘도·색, 스포이트)·점 제거(Q, 힐링·복제, 먼지 3개)·변형(수직 원근으로 건물 세로선 세우기, 원본 밖 검정). 새 도구를 쓴 사진은 이전 빌드에서 열리지 않는다. Linux 통과, Windows 미확인
- [ ] **F 내보내기 Windows 확인** — [안내 4.18](guides/followup-owner-validation.md#418-lightroom-내보내기-f1f4-이름-템플릿프리셋이전-설정선명화메타데이터-roadmap_131-f1f4)의 이름 템플릿·내 프리셋(재시작 유지)·Ctrl+Alt+Shift+E·출력 선명화·메타데이터(탐색기 속성에 제목·저작권·태그). 저장 형식 변경 없음. Linux 통과, Windows 미확인
- [ ] **roadmap_132 G1·G2 Windows 확인(PED14·스택 설정)** — [안내 4.19](guides/followup-owner-validation.md#419-roadmap_132-g1g2-보정-전-좌우분할마스크-8개)의 Y 좌우·Shift+Y 분할(같은 구도, 앱 중립 현상)·마스크 5~8(칠하기 없음, 재시작 유지)·studio.exe 스택 16MiB 확인(`dumpbin /headers`). Linux 통과, Windows 미확인
- [ ] **roadmap_132 G3·G4 Windows 확인(출력 색공간·EXIF·내장 ICC)** — [안내 4.20](guides/followup-owner-validation.md#420-roadmap_132-g3g4-출력-색공간-jpegtiff-exif내장-icc)의 Display P3 JPEG·Adobe RGB TIFF를 색 관리 앱에서 sRGB 출력과 비교, JPEG 촬영 정보·날짜 폴더, Adobe RGB JPEG 가져오기 채도. 저장 형식 변경 없음. Linux 통과, Windows 미확인
- [ ] **roadmap_132 G6 Windows 확인(자동 Upright·먼지 찾기)** — [안내 4.21](guides/followup-owner-validation.md#421-roadmap_132-g6-자동-upright-먼지-찾기)의 변형 패널 Upright 자동·수평·수직·전체·끄기(건물 세로선, 수평선, 자르기 유지), 점 제거 도구에서 A 먼지 찾기와 감도. 저장 형식 변경 없음. Linux 통과, Windows 미확인
- [ ] **roadmap_132 G9 Lightroom 호환 XMP 확인** — [안내 4.22](guides/followup-owner-validation.md#422-roadmap_132-g9-lightroom-호환-xmp점-제거마스크변형)의 우리 사이드카를 Lightroom Classic에서 읽기(점 위치·방사 안쪽·원근 부호·세로 사진 좌표), Lightroom 사이드카 가져오기. 최신 형식(`RetouchAreas`·`MaskGroupBasedCorrections`) 사이드카 샘플을 주면 읽기를 더한다. 저장 형식 변경 없음. Linux 통과, Lightroom 미확인
- [ ] **roadmap_132 G5·G7·G8 Windows 확인(Auto Sync·HEIC·휴지통·렌즈 프로필)** — [안내 4.23](guides/followup-owner-validation.md#423-roadmap_132-g5g7g8-auto-syncheic휴지통렌즈-프로필)의 자동 동기화(노란 `자동 켜짐`, 바뀐 값만, 일괄 되돌리기 한 번), HEIC 가져오기(Microsoft Store 'HEIF 이미지 확장'·'HEVC 비디오 확장' 필요, 세로 사진 방향), 디스크에서 삭제(휴지통 복원), 렌즈 `프로필 보정`(DNG 또는 lensfun 폴더). 저장 형식 변경 없음. Linux 통과(WIC는 타입 검사만), Windows 미확인
- [ ] **E1~E4 도구 확장 Windows 확인(PED11)** — [안내 4.16](guides/followup-owner-validation.md#416-lightroom-도구-확장-e1e4-효과8밴드파라메트릭-곡선대상-조정-roadmap_131-e1e4)의 비네팅(잘린 흰색이 회색으로 어두워짐, 자르기 중심)·그레인(출력 포함)·8밴드 순서와 주황 밴드 분리·기존 HSL 편집 불변·파라메트릭 곡선·대상 조정(끌어도 이동 안 함, Esc)·XMP crs. 새 조절을 쓴 사진은 이전 빌드에서 열리지 않는다. Linux 통과, Windows 미확인

---

## J. 렌즈 프로필 데이터 라이선스 결정 (roadmap_131 E9)

Lightroom의 "Enable Profile Corrections"처럼 카메라·렌즈 EXIF로 왜곡·비네팅·색수차를 자동 보정하려면 렌즈 프로필 자료가 필요하다. 후보는 **lensfun**(자료 CC BY-SA 3.0, 라이브러리 LGPL-3)과 제조사 내장 보정 정보(DNG·일부 RAW의 opcode·메이커노트)다.

- [ ] lensfun 자료(CC BY-SA 3.0)를 앱에 번들해도 되는지(저작자 표시·동일 조건 변경 허락이 배포 패키지와 상용 판매에 주는 영향) 결정한다. [E. 변호사 검토](#e-상용-배포-전-변호사-검토-기존-6)와 함께 판단해도 된다.
- [ ] 허용하지 않으면 제조사 내장 보정 정보(DNG `OpcodeList`, 메이커노트)만 쓰는 범위로 한정할지 결정한다.

2026-10-02 오너 요청으로 **번들 없이** G8을 구현했다([ADR-0153](adr/ADR-0153-렌즈-프로필은-DNG-내장-보정과-사용자-lensfun-자료로.md)): DNG 내장 보정(OpcodeList3)과 사용자가 직접 받은 lensfun 폴더를 읽는다.
위 두 결정은 **앱에 lensfun 자료를 기본 포함할지**에만 남는다. 포함하기로 하면 기본 폴더만 정하면 된다.

## #8 Tauri 전제 패키지와 디스플레이 세션 (보류)

- [ ] 보류 — 재개 조건 미충족

UI는 egui로 구현했다(ADR-0011·0012). Tauri 패키지 설치와 Linux 모니터 잠금 해제는 현재 오너 테스트의 선행 조건이 아니다.
로드맵116에서 현 구조 유지 조건을 기록했다([ADR-0108](adr/ADR-0108-의존성-캐시-유지와-구조-전환-조건.md)).
Tauri가 필요한 구체적 요구가 확인되어 도입을 결정할 때만 다시 연다. 당시 명령·관측은 정리 전 이력
(`git show dd864b4:docs/state/20260903_232316.md`)에 있다.

---

## 완료·종결된 항목

| 항목 (기존 번호) | 결과 | 날짜 |
|---|---|---|
| NVIDIA 드라이버 복구 (#1) | 오너가 설치·재부팅, GTX 1070 / 535.309.01, 성능 게이트 3개 통과. 원인은 SecureBoot + 미등록 MOK 키 | 2026-09-03 |
| libjpeg 개발 패키지 설치 (#2) | 조치 불필요 — sudo 없는 vendor 빌드로 `0xd0`·손실 DNG 해독 확인([ADR-0109](adr/ADR-0109-sudo-없는-libjpeg-빌드와-손실-DNG-검증.md)). Windows 소스 링크 구현은 완료(ADR-0120), 실기 해독 확인은 G에 남음 | 2026-09-23 |
| 측정용 GPU — 중급 (#3 일부) | GTX 1070 측정 완료. 내장그래픽은 H 항목으로 이관 | 2026-09-03 |
| 데모자이킹 육안 판정 X-Trans (E3) | 오너 판정 "괜찮다" | 2026-09-05 |
| Sony 보랏빛·어두움 (#10 일부) | 보랏빛 해소·많은 사진 어두움 개선 오너 확인. 회색 느낌은 장기 보류, 밝은 표본은 H | 2026-09-06 |
| Windows 기본 실행·폴더 가져오기·두 사진 값 유지 (#10 일부) | 오너 보고. 전체 시나리오 판정은 A(W1/W2) | 2026-09-06 |
| GitHub Actions 결제/지출 한도 (#11) | 조치 불필요로 종결 — CI 전체 중단([ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md)) | 2026-09-06 |
| 슬라이더·현상 영역 떨림 (#41) | 수정본에서 "ui 흔들림 없이 잘된다" | 2026-09-12 |
| UI 업그레이드 외관 (#43 일부) | "훨씬 보기 좋다". 세부 DPI/키보드는 A(W4) | 2026-09-12 |
| RTX 5080 Dx12 FXC/DXC 비교 (#45) | DXC 진단 전체 완료, Dx12/DXC 실제 창·ARW 보정/저장/내보내기/재실행 정상. 새 ZIP의 DynamicDxc는 B/W6 | 2026-09-12 |
| XMP 클릭 후 시작 정지 (#40 시작 부분) | Dx12/DXC 경로에서 창 열림 확인. XMP 클릭 세부는 A(W1/W2) | 2026-09-12 |
| Windows 시작 장애(Vulkan·Dx12 첫 프레임 교착) | 수정 `733f2bc` 후 오너 "잘된다" | 2026-09-19 |
