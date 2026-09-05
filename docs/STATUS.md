# 기술 현황 (STATUS)

> 기준일: 2026-09-05 · 브랜치 `dev`
> 상위: [project.md](./plan/project.md) · 결정 기록: [docs/adr/](./adr/) · 오너 조치: [OWNER-ACTIONS.md](./OWNER-ACTIONS.md)

이 문서 하나만 읽으면 **지금 무엇이 서 있고 무엇이 열려 있는지** 알 수 있게 하는 것이
목적이다. 세부 근거는 각 절에서 원 문서로 연결한다.

`docs/state/`의 시점별 스냅숏과 역할이 다르다. 그쪽은 **그때의 기록**이고 이 문서는
**지금의 사실**이다. 사실이 바뀌면 이 문서를 고친다.

---

## 0. 한 문단 요약

RAW 한 장을 열어 GPU로 현상하고 편집해 내보내는 경로가 **끝에서 끝까지 동작한다.**
Phase 0의 성능 게이트 3개를 실측으로 통과했고, Phase 1의 완료 조건 6개 중 5개가
충족되었다. 남은 하나(E2c 유채색 ΔE)는 코드가 아니라 **차트 제조사 기준값**을 기다리는
상태다. 라이브러리(사진 1만 장 관리)는 아직 시작하지 않았다.

---

## 1. 지금 되는 것 / 안 되는 것

### 된다

| 기능 | 어디서 | 비고 |
|---|---|---|
| RAW 열기 (11개 브랜드) | `crates/raw` | LibRaw 0.22.2를 소스에서 컴파일해 정적 링크 |
| 임베디드 프리뷰 추출 | `photo-raw::preview` | JPEG. 열기 체감을 좌우한다 |
| 베이어 방향성 데모자이킹 | `develop.wgsl` | 경계 폭 0.78px — 정답과 일치 |
| X-Trans 전용 데모자이킹 | `develop.wgsl` | 경계 폭 1.35px. 육안 판정 통과(E3) |
| 비CFA 입력 (linear DNG, Foveon) | `develop.wgsl` | 데모자이킹을 건너뛰는 별도 경로 |
| 노출·대비·섀도·하이라이트 | `photo-core::edit` | 모두 중립값에서 항등 |
| 레벨 (블랙/화이트 포인트) | 〃 | |
| HSL 6밴드 | 〃 | 색상·채도·명도 |
| 하이라이트 여유 | 〃 | 화이트 레벨을 넘는 밝기를 담는다 |
| 이미지 방향 적용 | `photo-core::orientation` | 세로 촬영 |
| XMP 사이드카 왕복 | `photo-core::xmp` | 왕복 후 현상 결과가 바이트 일치 |
| 창에 표시하고 편집 | `apps/studio` | egui + wgpu, 우리 GPU 디바이스를 공유 |
| PNG 내보내기 | 〃 | 전체 해상도 |
| 합성 프레임으로 성능 측정 | `develop --synthetic` | RAW 파일 없이 잰다 |

### 안 된다 (알고 있는 것)

| 못 하는 것 | 원인 | 다룬 곳 |
|---|---|---|
| Nikon Z8/Z9 **High Efficiency** 파일 | LibRaw 0.22가 압축을 풀지 못한다 | [camera-matrix §3.1](./plan/camera-matrix.md), [OWNER-ACTIONS #7](./OWNER-ACTIONS.md) |
| Canon CR3의 **임베디드 프리뷰** | H.265로 들어 있어 우리 스택으로 못 푼다 | [camera-matrix §3.2](./plan/camera-matrix.md) |
| 손실 압축 DNG | libjpeg 미설치로 **미검증** (미지원 확정이 아니다) | [OWNER-ACTIONS #2](./OWNER-ACTIONS.md) |
| 유채색 정확도 판정 (E2c) | 차트 기준값이 없다 | [OWNER-ACTIONS #9](./OWNER-ACTIONS.md) |
| 사진 여러 장 관리 | 아직 만들지 않았다 — Phase 2 | [roadmap_03.md](./plan/roadmap_03.md) |
| 로컬 보정 (브러시·그라디언트) | Phase 3 | |
| 색 그레이딩, 곡선 UI | 의도적으로 미루었다 | [research-agenda.md](./plan/research-agenda.md) |

---

## 2. 구조 지도

### 2.1 크레이트와 앱

```
crates/core   photo-core   중립 데이터 모델, 편집 명세, 색 계산, XMP. GPU를 모른다
crates/raw    photo-raw    LibRaw 심(C ABI) + RawDecoder 트레이트. 추출만 한다
crates/gpu    photo-gpu    wgpu 컨텍스트, WGSL 셰이더, 타일링, 서피스

apps/studio          최소 UI — 열기·편집·내보내기 (egui)
apps/develop         CLI 현상 + 성능 측정 (--bench, --synthetic)
apps/preview         프리뷰 경로 실험
apps/colorcheck      색 정확도 측정 (E2a/E2b/E2c)
apps/qualitycheck    데모자이킹 화질 측정 (합성 참값 대조)
apps/highlightcheck  하이라이트 계조 측정 (Spearman 순위상관)
apps/raw_dump        RAW 메타데이터 진단
```

Rust 약 18,700줄, WGSL 약 1,370줄, 테스트 **260개**.

### 2.2 데이터 흐름

```
RAW 파일
  └ LibRaw (추출기 역할만 — dcraw_process는 심 헤더에 없다)
      └ RawFrame  ← 중립 데이터 모델. 여기부터 LibRaw를 모른다
          └ wgpu 업로드 (타일 단위, 무복사)
              └ develop.wgsl
                  └ RGBA8 출력 → 화면 블릿 또는 PNG
```

핵심 성질은 **업로드 크기가 타일에 비례하고 센서 크기와 무관**하다는 것이다. 그래서
프레임 비용이 센서 해상도가 아니라 **출력 픽셀 수**에만 비례한다(약 1.1ms/MP).

### 2.3 현상 파이프라인 단계 순서

```
블랙 레벨 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 행렬
  → 노출 → 레벨 → 톤 곡선 → HSL → 하이라이트 여유 → 색역 맞춤 → 감마
```

각 단계는 **중립값에서 정확히 항등**이다. 이것이 회귀를 잡는 가장 강한 성질이다 —
값을 건드리지 않았는데 출력 바이트가 바뀌면 그 단계가 틀린 것이다.

---

## 3. 실측으로 확정된 사실

추정이 아니라 실행 결과만 적는다.

### 3.1 성능 — Phase 0 게이트 3개 통과

측정 환경: GTX 1070 / Vulkan / Linux Mint 22.3. 근거: [phase0-benchmark.md](./plan/phase0-benchmark.md)

| 지표 | 목표 | 실측 (최악값) | 판정 |
|---|---|---|---|
| 슬라이더 → 프리뷰 갱신 p95 | < 16ms | **2.50ms** | ✅ 6.4배 여유 |
| 전체 보정 경로, 4K 목표 (E5) | < 16ms | **14.34ms** (코퍼스 12/12 통과) | ✅ |
| 60MP RAW 최초 열기 | < 1.5s | **0.87s** (디코딩이 지배) | ✅ |
| GPU 메모리 피크 | < 2GB | **0.35GB** | ✅ |

Windows/D3D12 측정은 **통과 보고를 받았으나 수치가 아직 문서에 없다**
([OWNER-ACTIONS #4](./OWNER-ACTIONS.md)).

성능에 대해 알아낸 비직관적 사실 둘.

1. **홀수 축소 배율이 3배 느리다.** 홀수 배율에서는 CFA 패리티가 픽셀마다 번갈아
   바뀌어 워프 안의 분기가 갈라진다. 베이어에만 있는 현상이고 X-Trans에는 없다
   (X-Trans의 균일 루프에는 사이트별 분기가 없다). → [§5.1](./plan/phase0-benchmark.md)
2. **2D 블랙 패턴 조회가 1.65배 비싸다.** 그런데 대부분의 카메라는 패턴이 균일해서
   스칼라로 접을 수 있었다. → [§5.4](./plan/phase0-benchmark.md)

### 3.2 색 — E2a·E2b 통과, E2c 대기

근거: [color-accuracy.md](./plan/color-accuracy.md)

| 기준 | 목표 | 실측 | 판정 |
|---|---|---|---|
| E2a 중성 축 최대 C\*ab | < 2.0 | **1.73** (평균 0.72) | ✅ |
| E2b 그레이 램프 단조성 | 단조 감소 | 유지 | ✅ |
| E2c 유채색 ΔE\*ab | < 3 | — | ⏸ 기준값 없음 |

E2c는 **기준값을 추측해 넣지 않는다.** 틀린 기준값으로 재면 하네스 자체가 무의미해지고,
그것이 맞는지 확인할 방법도 없다. 하네스는 기준값 파일을 주면 바로 쓰는 형태로
만들어 두었다.

색차는 CIE76 ΔE\*ab를 쓴다. ΔE00이 지각 균등성 면에서 낫지만 구현의 정확성을 공개
시험 데이터로 검증해야 하며, 검증되지 않은 색차는 **틀렸는지 알 수 없는 숫자**가 된다.

### 3.3 화질 — 데모자이킹

근거: [demosaic-quality.md](./plan/demosaic-quality.md), [E3-육안-판정.md](./E3-육안-판정.md)

| 경로 | 경계 폭 | 정답 | 비고 |
|---|---|---|---|
| 베이어 (방향성) | **0.78px** | 0.78px | 일치 |
| X-Trans | **1.35px** | 0.78px | 1.7배 무르다. 개선 전 3.36px |

X-Trans는 수치상 베이어보다 무르지만 **육안 판정(E3)을 통과했다**(2026-09-05).
수치가 나쁘다고 화질이 나쁜 것은 아니며, 그래서 사람이 봐야 했다.

### 3.4 카메라 호환성 — 11개 브랜드 13개 파일

근거: [camera-matrix.md](./plan/camera-matrix.md). 회귀 테스트가 코퍼스를 매번 검증한다.

전부 열리고 메타데이터가 나온다. 제약은 §1의 "안 된다" 표에 있는 셋이다.

### 3.5 임포트 비용 (2026-09-05 신규 측정)

Phase 2의 전제가 되는 수치다. 한 장을 그리드에 올리는 데 드는 **실제 작업**만 잰
것이며 PNG 쓰기는 뺐다. 측정: `develop --preview --max-width 1600`, GTX 1070.

| 경로 | 파일 | 열기+디코딩+현상 |
|---|---|---|
| **임베디드 JPEG** | DJI FC6310 | 6.2ms |
| | Sony ILCE-1 (53.5MP) | 11.9ms |
| | Nikon Z8 | 17.4ms |
| | Canon 5D Mark IV | 56.6ms |
| | Fujifilm X-T50 | 82.0ms |
| | Sigma SD1 Merrill | 106.3ms |
| **센서 경로** | Canon EOS R5 Mark II (CR3) | **547.8ms** |
| | Hasselblad CFV-50c (3FR) | **888.9ms** |

**약 50배 차이가 나고, 그 차이가 Phase 2의 설계를 결정한다.** 사진 1만 장이면
임베디드 경로는 수 분이지만 센서 경로는 1.5~2.5시간이다. 센서 경로 비용의 거의 전부가
**RAW 디코딩**이며(536ms 중 현상은 10ms), GPU를 더 빠르게 해도 줄지 않는다.

---

## 4. 결정 색인 (ADR)

| # | 결정 | 한 줄 |
|---|---|---|
| [0001](./adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md) | 개발 OS와 출시 타겟 | Linux에서 개발하고 Windows로 출시. 불일치는 CI 매트릭스와 실기 측정으로 통제 |
| [0002](./adr/ADR-0002-저장소-및-크레이트-구조.md) | 크레이트 구조 | core는 GPU를 모르고 raw는 LibRaw를 가둔다 |
| [0003](./adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) | LibRaw 라이선스 | CDDL-1.0 수령 → 정적 링크 + 독점 상용 배포 가능. 금지 컴포넌트는 **매크로를 정의하지 않아** 켜질 수 없다 |
| [0004](./adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md) | 디코더 추상화 | 좁은 C ABI 심. `dcraw_process()`가 헤더에 없어 호출 경로가 존재하지 않는다 |
| [0005](./adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md) | 헤드리스 개발 | 창 없이 오프스크린 + 타일 단위. GPU가 없던 기간을 이것으로 건넜다 |
| [0006](./adr/ADR-0006-Phase-1-착수-판정.md) | Phase 1 착수 | 조건부 Go. 조건 C1 = Windows D3D12 측정 |
| [0007](./adr/ADR-0007-톤-매핑과-색역-맞춤-색상-보존-방식.md) | 톤·색역 | 확장 Reinhard. H=1에서 대수적으로 항등 |
| [0009](./adr/ADR-0009-베이어-방향성-데모자이킹.md) | 베이어 데모자이킹 | 방향 적응. 경계 폭 3.41 → 0.78px |
| [0010](./adr/ADR-0010-X-Trans-전용-데모자이킹.md) | X-Trans | 전용 경로. 베이어 커널을 재사용할 수 없다 |
| [0011](./adr/ADR-0011-최소-UI-스택-선택.md) | UI 스택 | egui + wgpu. 우리 GPU 디바이스를 공유해 CPU 왕복이 없다 |

ADR-0008은 결번이다.

---

## 5. 열려 있는 것

### 5.1 오너 조치 — [OWNER-ACTIONS.md](./OWNER-ACTIONS.md)

| # | 항목 | 상태 |
|---|---|---|
| 4 | Windows D3D12 측정 | 통과 보고를 받았으나 **수치 미기록** |
| 9 | SpyderCHECKR 기준값 | E2c를 막고 있다 |
| 2 | libjpeg 설치 | 손실 압축 DNG 검증 |
| 5 | LibRaw 소스 공개 호스팅 | 첫 배포 전 (CDDL 3.1 이행) |
| 6 | 변호사 검토 | Phase 4 이전 |
| 7 | Nikon HE 대응 방침 | 결정 필요 |

### 5.2 지금 막혀 있는 외부 요인

`raw.pixls.us`(코퍼스 호스트)가 2026-09-05 현재 응답하지 않는다. DNS는 정상이나 443
TCP가 타임아웃이고 ping이 100% 손실이며, 모체 사이트 `pixls.us`는 HTTP 200이다. 서버
쪽 장애이며 우리 환경 문제가 아니다.

이것 때문에 측정이 막히지 않도록 `develop --synthetic`을 만들었고, E3 판정용 크롭은
`docs/images/e3/`에 넣어 두었다.

### 5.3 미결정 (제품)

제품명·브랜딩이 미정이며 여기에 **XMP 네임스페이스 URI가 묶여 있다.** 배포 후에는
바꿀 수 없으므로 출시 전 확정이 필수다([xmp-compatibility.md §3.1](./plan/xmp-compatibility.md)).

---

## 6. 재현 방법

```bash
# 빌드 전제 — LibRaw 소스를 vendor/ 아래에 받는다
./scripts/build-libraw.sh              # Linux/macOS
powershell -File scripts\fetch-libraw.ps1   # Windows

# 전체 테스트 (260개)
cargo test --workspace --features photo-raw/libraw

# 정적 검사 — CI와 같은 기준
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features photo-raw/libraw -- -D warnings

# 성능 측정 (RAW 파일 불필요)
cargo run --release -p develop --features libraw -- \
    --synthetic 8660x5784 --max-width 1600 --bench 50

# UI 띄우기
cargo run --release -p studio --features libraw
```

**피처 두 갈래를 모두 확인해야 한다.** `--features libraw` 없이도 워크스페이스가
빌드되어야 하며, 실제로 이 규칙을 어긴 커밋을 CI가 잡은 적이 있다.

Windows에서 백엔드를 고르려면 `$env:WGPU_BACKEND = "dx12"`. 자세한 사항은
[RUN.md](./RUN.md).

---

## 7. 함정 모음 — 다시 밟지 않기 위해

이 프로젝트에서 실제로 시간을 잡아먹은 **조용한 실패**들이다. 공통점은 오류가 나지
않고 잘못된 결과가 나온다는 것이다.

| 함정 | 증상 | 원인과 교훈 |
|---|---|---|
| `WGPU_BACKEND`이 무시된다 | 백엔드를 바꿔도 같은 것이 잡힌다 | wgpu를 `default-features = false`로 쓰면 `std`가 꺼지고, 그러면 환경 변수 조회가 통째로 no-op이 된다. **경고조차 없다** |
| LibRaw가 매번 재컴파일 | 빌드마다 42초 | `cargo:rerun-if-changed`를 **없는 경로**에 걸면 "항상 다시"가 된다. 존재하는 가장 가까운 조상으로 걸어야 한다 |
| 파일이 없는데 "읽을 수 없습니다" | 디코더 결함으로 오해 | 부재와 읽기 실패는 사용자가 취할 행동이 다르다. `DecodeError::NotFound`로 분리했다 |
| 중립 레벨이 출력을 바꾼다 | 코퍼스 12장 전부 바이트가 달라짐 | 색역 밖 색의 휘도가 0 이하라 검정으로 잘렸다. 중립일 때 **정확히 조기 반환**해야 한다 |
| HSL이 아무 일도 안 한다 | 슬라이더가 무반응 | 파라미터 리터럴에 `spec.hsl()`이 아니라 `[[0.0;3];6]`이 하드코딩되어 있었다 |
| 셰이더 파라미터가 어긋난다 | 값이 엉뚱한 필드로 들어감 | `#[repr(C)]`와 WGSL 유니폼의 16바이트 배열 정렬이 다르다. 배열은 구조체 끝으로 보내고 패딩을 명시한다 |
| PowerShell이 한글에서 구문 오류 | `.ps1` 파싱 실패 | PowerShell 5.1은 BOM 없는 `.ps1`을 ANSI로 읽는다. **UTF-8 BOM 필수** |
| `git checkout <경로>`로 작업 손실 | 미커밋 변경이 사라짐 | 이 프로젝트에서 두 번 발생했다. 실험 전에 커밋한다 |
| `pkill -f "..."`가 자기 셸을 죽인다 | 종료 코드 144 | 패턴이 자기 명령줄과도 맞는다. `pkill -x <이름>`을 쓴다 |

측정 방법에 대한 교훈도 하나 있다. **합성 데이터로 성능을 재려면 분기 발산까지
닮아야 한다.** 규칙적인 무늬만으로 만든 프레임은 실제 파일보다 17% 빨랐다
([phase0-benchmark §10](./plan/phase0-benchmark.md)).

---

## 8. 이 프로젝트가 일하는 방식

문서에 반복해서 나타나는 규칙을 명시해 둔다.

1. **먼저 재고, 측정이 계획과 어긋나면 계획을 고친다.** 실제로 로드맵 항목 셋이
   측정 때문에 의미가 바뀌었다 — B2는 복원이 아니라 렌더링 범위 문제였고, B3는
   지금 넣으면 항등이며, C4의 절반은 베이어에서 원리적으로 불가능하다.
2. **부정적 결과를 지운다.** 실패한 시도는 이유와 함께 남긴다. 남기지 않으면
   누군가 같은 것을 다시 시도한다. → [research-agenda.md](./plan/research-agenda.md)
3. **기준값을 추측하지 않는다.** 검증할 수 없는 숫자로 재면 하네스가 무의미해진다.
4. **위험한 것을 먼저 한다.** 배선보다 셰이더 수학을 먼저 맞춘다.
5. **코퍼스 바이트 비교가 최종 회귀 방어선이다.** 단위 테스트가 놓친 결함 둘을
   이것이 잡았다.
