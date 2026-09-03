# Roadmap 01 — Phase 0: 기반 검증 (Foundation Spike)

> 작성일: 2026-09-02 · 최종 갱신: 2026-09-03 · 상위 문서: [project.md](./project.md) · 상태: **W1~W5 완료 (성능 판정만 유예)**
> 대상 기간: 6주 (W1~W6) · 목적: **본 개발 착수 여부를 판단할 근거를 만든다**
> 진행 상황: **W1~W5 완료** — ADR-0001~0005, 코퍼스 11개 브랜드 13개 파일, 테스트 79개.
> GPU 드라이버 복구가 불가능해(외부 시스템) **소프트웨어 렌더링으로 정확성을 전부 검증**하고 성능 게이트 판정만 유예했다([ADR-0005](../adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md)).
> R1·R4·R7 해소, R8 우회, R2 현실화(Nikon HE). 남은 것은 **W6 기능 판정**과 하드웨어 GPU 환경 확보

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
| D1 | 60MP급 RAW 1장을 열어 GPU로 현상해 **파일로 출력**한다 | `develop` 실행 결과 PNG + 로그 (ADR-0005 D3) |
| D2 | 노출 슬라이더 드래그 시 프리뷰 갱신 p95 < 16ms | 자동 계측 (**하드웨어 GPU 환경 필요 — 유예**) |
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
- [~] **[블로커] NVIDIA 드라이버 복구** — **불가 확정**. 개발 머신이 외부 시스템이라 재부팅·MOK 등록을 수행할 수 없다. 소프트웨어 렌더링으로 우회 ([ADR-0005](../adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md))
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
- [~] Tauri v2 빈 창 + wgpu 서피스에 단색 렌더링 — **Phase 1 최소 UI로 이월** (디스플레이 없음, ADR-0005 D3). 대신 **헤드리스 wgpu 컨텍스트 + 오프스크린 렌더링 확보**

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

### W4 — GPU 파이프라인 최소 경로 ✅ **완료**
**목표: "화면에 사진이 뜬다"** → ADR-0005 D3에 따라 **"파일로 사진이 나온다"**

- [x] wgpu 초기화 · 헤드리스 컨텍스트 (`photo-gpu::GpuContext`)
- [x] 16비트 정수 텍스처 업로드 (`R16Uint`) — 센서값을 손실 없이 올린다
- [x] WGSL 셰이더로 최소 파이프라인 구현 (`shaders/develop.wgsl`)
  ```
  블랙/화이트 레벨 → 화이트밸런스 → 데모자이킹 → 색공간 변환 → 노출 → sRGB 감마
  ```
- [x] 블랙 레벨 **2D 패턴** 지원 — 카메라 1/4이 이 형태다 (ADR-0004 §4.5)
- [x] 데모자이킹은 동작 우선 — 거리 가중 색 평균. 베이어와 X-Trans를 **같은 코드로** 처리
  - 고품질(RCD/AMaZE 등) 알고리즘은 Phase 1 과제로 이월 (roadmap_02 §3.2)
- [x] Preview 해상도 별도 경로 — GPU에서 정수 배수 축소 (`DevelopParams::scale`)
- [x] **타일링** — 대형 센서가 텍스처 한계를 넘어 필수가 되었다 (ADR-0005 §4.1)
- [x] 결과를 sRGB PNG로 출력 → **D1 달성**

**검증**: 카메라 7종 현상 성공 (Canon CR2/CR3, Nikon NEF, Sony ARW, Fujifilm RAF,
Panasonic RW2, OM ORF, Leica DNG, DJI DNG, Hasselblad 3FR). 실행 테스트 8개.

**산출물**: `apps/develop` (RAW → PNG), ~~ADR-0005(색 관리 기준)~~ → **ADR-0006으로 번호 이동**,
[ADR-0005](../adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md)(소프트웨어 렌더링 전략)

---

### W5 — 실시간성 계측 & 최적화 (하네스 완료 / 판정 유예)
**목표: "숫자로 16ms를 증명한다"**

- [x] 프레임 계측 하네스 구축 — `develop --bench <n>`
  - p50 / p95 / p99 / 최소 / 최대 기록 (평균만 보지 않는다)
  - **업로드를 반복에서 제외** — 슬라이더 조작 중 센서는 바뀌지 않으므로 실제 동작과 맞춘다
  - 어댑터가 소프트웨어면 게이트 판정 대신 **무효 표시**를 낸다 (ADR-0005 D2)
- [x] 업로드/렌더링 분리 (`upload()` / `render()`) — 반복 렌더링 시 센서 재사용
- [x] 타일링 도입 — 텍스처 한계 회피 (계획보다 앞당겨짐)
- [ ] ROI 적용 — 화면 가시영역만 처리
- [ ] 축소 렌더링용 센서 사본 재사용 — 현재 1/6 Preview에 센서 87MB를 낭비 (ADR-0005 §4.6)
- [ ] 3종 이상 GPU에서 측정 (고사양 / 중급 / 내장그래픽) — **하드웨어 환경 필요**
- [ ] **[필수] Windows 실기에서 D3D12 백엔드 측정** (ADR-0001 D4-4)
- [~] **D2 판정** — **유예**. 소프트웨어 렌더러 수치는 게이트 근거로 쓸 수 없다

**산출물**: [phase0-benchmark.md](./phase0-benchmark.md) (소프트웨어 기준선 + 판정 유예 명시), 계측 하네스

---

### W6 — 판정 & 이월
**목표: "가느냐 마느냐를 문서로 결정한다"**

- [ ] **기능 판정** — 파이프라인 정확성 / 카메라 커버리지 / 라이선스 (지금 가능)
- [ ] **성능 판정** — p95 < 16ms (하드웨어 GPU 환경 확보 후)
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
| ~~ADR-0005~~ | ~~소프트웨어 렌더링 기반 GPU 파이프라인 개발~~ | W4 — **완료** (계획에 없던 결정) |
| ADR-0006 | 색 관리 기준 (scene-referred, 작업 색공간, 32bit float) | Phase 1 |
| ADR-0007 | Phase 1 착수 Go/No-Go | W6 |

---

## 5. 리스크와 대응

| # | 리스크 | 영향 | 대응 |
|---|---|---|---|
| ~~R1~~ | ~~LibRaw CDDL 조건이 상용 배포에 부적합으로 판명~~ | ~~치명~~ → **해소** | ADR-0003으로 검증 완료 — CDDL-1.0은 파일 단위 카피레프트여서 정적 링크 + 독점 배포 가능. 잔여 과제는 소스 호스팅·고지 이행과 배포 전 변호사 검토 |
| R2 | CR3 / Nikon HE 등 최신 포맷 미지원 | **높음 (현실화)** | **Nikon HE/HE* 디코딩 불가 확인** — LibRaw가 압축을 못 푼다(태그 인식만). CR3는 센서 디코딩은 되나 프리뷰가 H.265라 그리드 경로 별도 필요. 선택지와 대응은 [camera-matrix.md §3](./camera-matrix.md) |
| R10 | 빌드 구성 실수로 라이선스 오염 (RawSpeed v1/v3=LGPL, DNGSDK/GPRSDK 활성화) | 중간 → **통제됨** | `scripts/build-libraw.sh`가 빌드 후 `LibRaw::capabilities()`를 검사해 위반 시 빌드 실패. 추가로 단위 테스트(`no_license_forbidden_components_are_linked`)와 CI 잡(`libraw-backend`)이 이중으로 검증 |
| R11 | Nikon HE 미지원으로 Z8/Z9 사용자층 이탈 | **높음** | Phase 1 착수 시 대응 방침 결정. 선택지: 미지원 명시 / rawler 실험적 지원 채택(단 LGPL-2.1 재검토 필요) / TicoRAW 상용 라이선스 |
| R3 | wgpu 백엔드별 동작·성능 편차 (Metal vs D3D12 vs Vulkan) | **높음↑** | 개발은 Linux/Vulkan, 출시는 Windows/D3D12로 불일치(ADR-0001). W1부터 CI에 Windows 포함, W5에 실기 D3D12 측정 필수화. Metal은 Phase 0 범위 외 공백으로 명시 |
| ~~R4~~ | ~~60MP × 32bit float 메모리 폭증~~ | ~~중간~~ → **구조로 해소** | 타일링이 W4부터 필수 구조가 되었다. 업로드 크기가 타일에 비례하므로 센서 크기와 무관하다. 실기에서 재확인 필요 |
| R5 | Tauri WebView ↔ GPU 서피스 합성 병목 | 중간 → **Phase 1 이월** | 디스플레이가 없어 W1에서 확인할 수 없었다. Phase 1 최소 UI에서 검증. 오프스크린 렌더링은 이미 동작하므로 최악의 경우 네이티브 창으로 전환 가능 |
| R6 | 스파이크 코드가 그대로 제품 코드가 되어버림 | 중간 | `/apps/spike`는 폐기 전제로 격리. Phase 1은 재작성으로 시작 |
| ~~R7~~ | ~~RAW 테스트 샘플 확보/저작권 문제~~ | ~~낮음~~ → **해소** | raw.pixls.us의 CC0 샘플 사용. 파일은 미커밋, `manifest.toml`로 체크섬 관리 |
| R8 | 개발 머신 GPU 드라이버 미작동 (SecureBoot MOK 미등록) | **치명 → 우회** | **복구 불가 확정**(외부 시스템). 소프트웨어 렌더링으로 정확성은 전부 검증하고 성능 판정만 유예 ([ADR-0005](../adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md)). 잔여 위험은 R3(백엔드 편차)로 흡수 |
| ~~R9~~ | ~~`BENCH-A`의 VRAM 8GB로 메모리 부족~~ | ~~중간~~ → **무효** | GPU를 쓸 수 없으므로 이 리스크는 성립하지 않는다. 대신 소프트웨어 렌더러의 낮은 텍스처 한계(8192)가 타일링을 조기에 강제해 결과적으로 R4를 해소했다 |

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

1. ~~1차 개발 OS 결정 → ADR-0001~~ ✅ **완료**
2. ~~NVIDIA 드라이버 복구~~ ❌ **불가 확정** — 외부 시스템. ADR-0005로 우회
3. ~~Rust 툴체인 + 저장소 스캐폴딩 + CI~~ ✅ **완료**
4. ~~LibRaw 라이선스 원문 검토~~ ✅ **완료** (ADR-0003)
5. ~~RAW 테스트 코퍼스 수집~~ ✅ **완료** (11개 브랜드 13개 파일)
6. ~~GPU 파이프라인 구현 + 계측 하네스~~ ✅ **완료** (ADR-0005)
7. **W6 기능 판정** — 파이프라인 정확성·카메라 커버리지·라이선스를 종합해 ADR-0007 작성
8. 하드웨어 GPU 환경 확보 → 성능 판정 ([OWNER-ACTIONS #3·#4](../OWNER-ACTIONS.md))
