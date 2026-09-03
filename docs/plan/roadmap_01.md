# Roadmap 01 — Phase 0: 기반 검증 (Foundation Spike)

> 작성일: 2026-09-02 · 최종 갱신: 2026-09-03 · 상위 문서: [project.md](./project.md) · 상태: **W4 대기 (GPU 블로커)**
> 대상 기간: 6주 (W1~W6) · 목적: **본 개발 착수 여부를 판단할 근거를 만든다**
> 진행 상황: **W1~W3 완료** (GPU 의존 항목과 손실 압축 DNG 제외) — ADR-0001~0004 완료, R1·R7 해소, **R2 현실화(Nikon HE 미지원)**. 코퍼스 11개 브랜드 13개 파일, 회귀 테스트 15개. 남은 블로커는 **GPU 드라이버 복구**

---

## 0. 이 단계의 성격

Phase 0은 제품을 만드는 단계가 **아니다**. 다음 두 가지 질문에 "예/아니오"로 답하기 위한 **버리는 코드(throwaway spike)** 단계다.

1. **성능 질문** — 우리가 고른 스택(Rust + wgpu + Tauri)으로 60MP RAW를 실시간(<16ms) 편집할 수 있는가?
2. **법적/호환성 질문** — LibRaw를 CDDL로 상용 배포할 수 있고, 주력 카메라 RAW를 실제로 다 열 수 있는가?

둘 중 하나라도 "아니오"면 Phase 1로 넘어가지 않고 스택 또는 디코더를 교체한 뒤 Phase 0을 재실행한다.
따라서 이 단계의 산출물은 **제품 코드가 아니라 "측정 수치 + 결정 기록(ADR)"**이다.

---

## 1. 완료 정의 (Definition of Done)

Phase 0은 아래 5개가 모두 충족될 때 종료한다.

| # | 완료 조건 | 검증 방법 |
|---|---|---|
| D1 | 60MP RAW 1장을 열어 GPU로 현상해 화면에 띄운다 | 데모 앱 실행 스크린샷 + 로그 |
| D2 | 노출 슬라이더 드래그 시 프리뷰 갱신 p95 < 16ms | 자동 계측 스크립트 결과 |
| D3 | 최소 5개 카메라 브랜드 RAW 디코딩 성공 | 테스트 코퍼스 자동 테스트 통과 |
| D4 | LibRaw CDDL 배포 조건 확정 (문서화) | 라이선스 원문 인용 ADR |
| D5 | Phase 1 착수 가부 결정 회의 완료 | Go/No-Go 결정 ADR |

---

## 2. 성능 게이트 (수치 기준)

측정은 **기준 머신**에서만 유효하다. 기준 머신은 `BENCH-A`로 고정되었다 ([ADR-0001](../adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md) §2 D3). 별도 명시가 없는 수치는 모두 `BENCH-A` 실측치를 뜻한다.

| 지표 | 목표 | 최소 허용 (조건부 통과) | 실패 |
|---|---|---|---|
| 슬라이더 → 프리뷰 갱신 (Preview 해상도) | p95 < 16ms | p95 < 33ms | ≥ 33ms |
| 60MP RAW 최초 열기 (디코드+데모자이크+표시) | < 1.5s | < 3.0s | ≥ 3.0s |
| 임베디드 썸네일 추출 1장 | < 30ms | < 60ms | ≥ 60ms |
| GPU 메모리 피크 (60MP, 32bit float) | < 2GB | < 4GB | ≥ 4GB |
| 100% 확대 팬(pan) 프레임 | 60fps 유지 | 30fps 유지 | 끊김 체감 |

> "조건부 통과"가 나오면 원인이 **아키텍처 한계**인지 **미최적화**인지 규명한 뒤 판단한다.
> 미최적화(예: ROI/타일링 미적용)라면 통과로 보고 Phase 1에서 해결, 아키텍처 한계면 스택 재검토.

---

## 3. 주차별 계획

### W1 — 환경 고정 & 골격
**목표: "빈 창이 뜨고, CI가 돈다"**

- [x] 1차 개발 OS 확정 (project.md 미결정 #2) → **[ADR-0001](../adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md)** 완료
- [x] 기준 벤치마크 머신 사양 문서화 → `BENCH-A` (ADR-0001 §2 D3)
- [ ] **[블로커] NVIDIA 드라이버 복구** — SecureBoot MOK 키 미등록으로 GPU 사용 불가. 절차: [OWNER-ACTIONS #1](../OWNER-ACTIONS.md#1-nvidia-드라이버-복구) (오너 직접 수행)
- [x] Rust 툴체인 설치 (rustup, 1.98.0 stable) 및 `rust-toolchain.toml` 버전 고정
- [x] 저장소 구조 확정 → **[ADR-0002](../adr/ADR-0002-저장소-및-크레이트-구조.md)** 완료
  ```
  /crates/core        photo-core — 플랫폼 독립 코어 (wasm32 빌드 CI 강제)
  /crates/raw         photo-raw  — RawDecoder 추상화 + 백엔드 (W2에 LibRaw 추가)
  /crates/gpu         photo-gpu  — wgpu 파이프라인 (W4에 wgpu 추가)
  /apps/spike         spike      — Phase 0 데모, 폐기 전제
  /docs               plan / adr / state
  /assets/test-raw    테스트 RAW 코퍼스 (파일 자체는 미커밋)
  ```
- [x] CI 구성: `fmt` + `clippy -D warnings` + `test` + 릴리스 빌드
- [x] **CI 매트릭스에 `windows-latest` 포함** (ADR-0001 D4-3)
- [x] `crates/core` wasm32 빌드 가능성 CI 검증 (플랫폼 독립 강제, ADR-0001 D4-1)
- [x] 첫 CI 실행에서 Windows 잡 통과 확인 — 4개 잡 전부 통과 (run 33642689938, 2026-09-02)
- [ ] Tauri v2 빈 창 + wgpu 서피스에 단색 렌더링 성공

**산출물**: 실행되는 빈 앱, 녹색 CI(Linux+Windows), ~~ADR-0001(개발 OS)~~ **완료**, ~~ADR-0002(저장소 구조)~~ **완료**

---

### W2 — RAW 디코딩 & 라이선스 확정
**목표: "RAW가 숫자로 들어온다"**

- [x] LibRaw 라이선스 원문(LGPL-2.1 / CDDL-1.0) 정독, 상용 배포 조건 정리 → **[ADR-0003](../adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)** 완료 (**D4 달성**)
  - 결론: **CDDL-1.0으로 정적 링크 + 독점 상용 배포 가능** → R1(치명) 해소
  - 의무는 LibRaw 소스 호스팅·고지 5개 항목으로 한정. 아키텍처 변경 불필요
  - 선택 컴포넌트(RawSpeed=LGPL, demosaic packs=GPL, DNG SDK, GPR SDK, OpenMP, LCMS) 전부 비활성 결정
  - 산출물: [docs/legal/third-party-notices.md](../legal/third-party-notices.md)
- [x] 빌드 스크립트에 configure 옵션 고정 → `scripts/build-libraw.sh`
- [x] `LibRaw::capabilities()` 검증을 빌드 스크립트에 내장 — 금지 컴포넌트 활성 시 빌드 실패
- [x] LibRaw 0.22.2 정적 빌드 성공 — `capabilities=0x40`(ZLIB만), 지원 카메라 1258종
- [ ] `libjpeg-dev` 설치 후 재빌드 — 현재 `JPEG=off`로 **손실 압축 DNG 디코딩 불가**. 절차: [OWNER-ACTIONS #2](../OWNER-ACTIONS.md#2-libjpeg-개발-패키지-설치)
- [ ] 빌드 스크립트를 CI에 편입
- [x] LibRaw FFI 바인딩 최소 구현 → **좁은 C ABI 심(shim) 채택** ([ADR-0004](../adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md)). bindgen보다 나은 이유: `dcraw_process` 미노출을 구조로 강제, LibRaw 버전 변화를 한 파일에 가둠, libclang 의존성 제거
- [x] `RawDecoder` trait 정의 + `LibRawFile` 백엔드 구현 (ADR-0004)
- [x] `RawFrame` 중립 데이터 모델 **확정** — `RawMetadata`/`ActiveArea`/`CfaPattern`/`BlackLevel`/`ColorCalibration`/`ThumbnailFormat`. 실측 기반으로 필드 결정
- [x] **`dcraw_process()` 호출 금지를 구조로 강제** — 심 헤더에 미선언이므로 Rust에서 호출 경로 자체가 없음
- [x] `raw_dump` CLI 작성 및 코퍼스 6종 실행 검증

**산출물**: `raw_dump` CLI, ~~ADR-0003(라이선스)~~ **완료**, ~~ADR-0004(RawDecoder 추상화)~~ **완료**

---

### W3 — 카메라 호환성 코퍼스
**목표: "우리가 지원한다고 말할 수 있는 카메라 목록이 생긴다"**

- [x] 테스트 코퍼스 구성 — **11개 브랜드 / 13개 파일** (요건 5개 브랜드·12개 바디 충족)
  - 출처: raw.pixls.us (전량 **CC0** — 재배포 조건 제약 없음, R7 해소)
  - 확보: `./scripts/fetch-corpus.sh` · 체크섬: `assets/test-raw/manifest.toml`
- [x] 각 파일에 대해 자동 회귀 테스트 작성 → `crates/raw/tests/corpus.rs` **15개 통과**
  - 코퍼스가 없으면 스스로 건너뛴다 (CI에서 "빨간 것이 정상"인 상태를 만들지 않기 위함)
- [x] 결과를 **지원 카메라 매트릭스**로 문서화 → [camera-matrix.md](./camera-matrix.md)
- [x] Nikon HE 실패 원인 조사 — LibRaw가 압축을 디코딩하지 못함(태그 인식만). rawler에 실험적 지원 진행 중(dnglab #835)
- [x] 압축 DNG 케이스 검증 — Leica·DJI 무손실 DNG 통과
- [ ] **손실** 압축 DNG 검증 — `libjpeg-dev` 필요 ([OWNER-ACTIONS #2](../OWNER-ACTIONS.md#2-libjpeg-개발-패키지-설치))

**산출물**: ~~`docs/plan/camera-matrix.md`~~ **완료**, ~~자동 테스트 스위트~~ **완료**

> ⚠️ RAW 샘플의 저작권·재배포 조건을 확인할 것. 저장소에 직접 커밋하지 말고 외부 경로 + 체크섬 관리 권장.

---

### W4 — GPU 파이프라인 최소 경로
**목표: "화면에 사진이 뜬다"**

- [ ] wgpu 초기화 · 32bit float 텍스처 업로드
- [ ] WGSL 셰이더로 최소 파이프라인 구현
  ```
  블랙/화이트 레벨 → 화이트밸런스 → 데모자이킹 → 색공간 변환 → 노출 → 출력 감마
  ```
- [ ] 데모자이킹은 이 단계에서 **품질보다 동작 우선** (bilinear 수준)
  - 고품질(AMaZE/RCD 등) 알고리즘 설계는 Phase 1 과제로 명시적 이월
- [ ] Preview 해상도(예: 화면 크기 기준 축소본) 별도 경로 확보 — 다중 해상도 파이프라인의 씨앗
- [ ] 처리 결과를 sRGB로 화면 표시 → **D1 달성**

**산출물**: 데모 앱에 RAW 1장 표시, ADR-0005(파이프라인 색 관리 기준: scene-referred / 작업 색공간)

---

### W5 — 실시간성 계측 & 최적화
**목표: "숫자로 16ms를 증명한다"**

- [ ] 프레임 계측 하네스 구축 — 슬라이더 입력 → 화면 반영까지의 end-to-end 지연 측정
  - 반드시 **p50 / p95 / p99** 로 기록 (평균만 보지 않는다)
- [ ] 캐싱 도입: 슬라이더가 노출만 건드릴 때 데모자이킹 결과 재사용
- [ ] ROI 적용: 화면에 보이는 영역만 처리
- [ ] 필요 시 타일링 도입 (GPU 메모리 게이트 초과 시)
- [ ] 3종 이상 GPU에서 측정 (고사양 / 중급 / 내장그래픽) — 최저 사양 마지노선 파악
  - `BENCH-A`(GTX 1070)는 "중급/구형" 계층에 해당 → 최신 세대 GPU와 내장그래픽 환경 추가 확보 필요
- [ ] **[필수] Windows 실기에서 D3D12 백엔드 측정** — 출시 타겟 백엔드이며 Linux 개발 환경에서는 검증 불가.
      **이 측정 없이는 Phase 1 Go 판정을 내리지 않는다** (ADR-0001 D4-4)
- [ ] 결과를 벤치마크 리포트로 작성 → **D2 판정**

**산출물**: `docs/plan/phase0-benchmark.md`, 계측 스크립트

---

### W6 — 판정 & 이월
**목표: "가느냐 마느냐를 문서로 결정한다"**

- [ ] 성능 게이트 결과 종합 (§2 표에 실측치 기입)
- [ ] 미결정 항목 정리 — project.md §8 표를 갱신
  - #1 플랫폼 확정 / #2 개발 OS / #5 RAW 디코더 최종 채택 → **Phase 0에서 확정**
  - #3 팀·예산 / #4 수익 모델 / #6 제품명 → Phase 0 범위 밖, 별도 트랙으로 명시
- [ ] **Go / No-Go 결정 ADR** 작성 (D5)
- [x] Phase 1 상세 로드맵 초안 작성 → [roadmap_02.md](./roadmap_02.md) (Go 판정 후 확정 예정)
- [ ] `docs/state/` 에 현재 상태 스냅샷 저장

**산출물**: ADR-0006(Phase 1 Go/No-Go), ~~roadmap_02.md 초안~~ **완료**, state 스냅샷

---

## 4. 작성할 ADR 목록

| ID | 주제 | 시점 |
|---|---|---|
| ~~ADR-0001~~ | ~~1차 개발 OS 및 기준 벤치마크 머신~~ | W1 — **완료** |
| ~~ADR-0002~~ | ~~저장소/크레이트 구조~~ | W1 — **완료** |
| ~~ADR-0003~~ | ~~LibRaw 라이선스 선택(CDDL) 및 배포 조건~~ | W2 — **완료** |
| ~~ADR-0004~~ | ~~RawDecoder 추상화 및 dcraw_process 미사용 원칙~~ | W2 — **완료** |
| ADR-0005 | 색 관리 기준 (scene-referred, 작업 색공간, 32bit float) | W4 |
| ADR-0006 | Phase 1 착수 Go/No-Go | W6 |

---

## 5. 리스크와 대응

| # | 리스크 | 영향 | 대응 |
|---|---|---|---|
| ~~R1~~ | ~~LibRaw CDDL 조건이 상용 배포에 부적합으로 판명~~ | ~~치명~~ → **해소** | ADR-0003으로 검증 완료 — CDDL-1.0은 파일 단위 카피레프트여서 정적 링크 + 독점 배포 가능. 잔여 과제는 소스 호스팅·고지 이행과 배포 전 변호사 검토 |
| R2 | CR3 / Nikon HE 등 최신 포맷 미지원 | **높음 (현실화)** | **Nikon HE/HE* 디코딩 불가 확인** — LibRaw가 압축을 못 푼다(태그 인식만). CR3는 센서 디코딩은 되나 프리뷰가 H.265라 그리드 경로 별도 필요. 선택지와 대응은 [camera-matrix.md §3](./camera-matrix.md) |
| R10 | 빌드 구성 실수로 라이선스 오염 (RawSpeed v1/v3=LGPL, DNGSDK/GPRSDK 활성화) | 중간 → **통제됨** | `scripts/build-libraw.sh`가 빌드 후 `LibRaw::capabilities()`를 검사해 위반 시 빌드 실패. 추가로 단위 테스트(`no_license_forbidden_components_are_linked`)와 CI 잡(`libraw-backend`)이 이중으로 검증 |
| R11 | Nikon HE 미지원으로 Z8/Z9 사용자층 이탈 | **높음** | Phase 1 착수 시 대응 방침 결정. 선택지: 미지원 명시 / rawler 실험적 지원 채택(단 LGPL-2.1 재검토 필요) / TicoRAW 상용 라이선스 |
| R3 | wgpu 백엔드별 동작·성능 편차 (Metal vs D3D12 vs Vulkan) | **높음↑** | 개발은 Linux/Vulkan, 출시는 Windows/D3D12로 불일치(ADR-0001). W1부터 CI에 Windows 포함, W5에 실기 D3D12 측정 필수화. Metal은 Phase 0 범위 외 공백으로 명시 |
| R4 | 60MP × 32bit float 메모리 폭증 | 중간 | 타일링을 W5로 앞당김. 필요 시 16bit float 검토 |
| R5 | Tauri WebView ↔ GPU 서피스 합성 병목 | 중간 | W1에서 조기 확인. 실패 시 네이티브 창 직접 렌더링으로 전환 |
| R6 | 스파이크 코드가 그대로 제품 코드가 되어버림 | 중간 | `/apps/spike`는 폐기 전제로 격리. Phase 1은 재작성으로 시작 |
| ~~R7~~ | ~~RAW 테스트 샘플 확보/저작권 문제~~ | ~~낮음~~ → **해소** | raw.pixls.us의 CC0 샘플 사용. 파일은 미커밋, `manifest.toml`로 체크섬 관리 |
| R8 | 개발 머신 GPU 드라이버 미작동 (SecureBoot MOK 미등록) | **치명(현재 발생 중)** | W1 선행 블로커로 지정. 복구 절차 ADR-0001 부록 A. 복구 전에는 성능 측정 일체 무효 |
| R9 | `BENCH-A`의 VRAM 8GB로 60MP×32bit float 처리 시 메모리 부족 | 중간 | R4와 연동. 타일링 도입을 W5보다 앞당길 수 있음. 최저 사양 검증 관점에서는 이득 |

---

## 6. 이 단계에서 "하지 않는" 것

혼선을 막기 위해 명시적으로 제외한다.

- 카탈로그 / SQLite / 라이브러리 UI — Phase 2
- 고품질 데모자이킹 알고리즘 (AMaZE, RCD 등) — Phase 1
- 마스크·로컬 조정 — Phase 3
- XMP 사이드카 읽기/쓰기 — Phase 1 후반
- 렌즈 보정 / 노이즈 제거 — Phase 1
- 디자인 시스템, 아이콘, 브랜딩
- 다국어, 설치 패키징, 업데이터

---

## 7. 즉시 착수 순서

1. ~~1차 개발 OS 결정 → ADR-0001~~ ✅ **완료** (2026-09-02)
2. **NVIDIA 드라이버 복구** (ADR-0001 부록 A) — 오너 직접 수행. GPU 관련 모든 작업의 선행 조건
3. ~~Rust 툴체인 설치 + 저장소 스캐폴딩 + CI 녹색화~~ ✅ **완료** (2026-09-02, ADR-0002) — Windows 잡 통과만 확인 대기
4. ~~**LibRaw 라이선스 원문 검토**~~ ✅ **완료** (2026-09-02, ADR-0003) — CDDL-1.0 채택, R1 해소
5. ~~RAW 테스트 코퍼스 수집~~ ✅ **완료** (CC0 샘플 6종, `scripts/fetch-corpus.sh`)
6. Tauri 창에 wgpu 단색 렌더링 (스택 실현 가능성 1차 확인) — **2번(드라이버 복구) 완료 후**
