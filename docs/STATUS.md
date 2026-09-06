# 기술 현황 (STATUS)

> 기준일: 2026-09-06 · 브랜치 `dev`
> 상위: [project.md](product/project.md) · 결정 기록: [docs/adr/](adr) · 오너 조치: [OWNER-ACTIONS.md](OWNER-ACTIONS.md)

이 문서 하나만 읽으면 **지금 무엇이 서 있고 무엇이 열려 있는지** 알 수 있게 하는 것이
목적이다. 세부 근거는 각 절에서 원 문서로 연결한다. 문서는 역할별 폴더로 정리했으며
제품 목표는 `product/`, 다음 계획은 `roadmaps/`, 검증 근거는 `validation/`에 있다.
전체 구조와 파일명 규칙은 [문서 안내](README.md)를 따른다.

`docs/state/`의 시점별 스냅숏과 역할이 다르다. 그쪽은 **그때의 기록**이고 이 문서는
**지금의 사실**이다. 사실이 바뀌면 이 문서를 고친다.

---

## 0. 한 문단 요약

**로드맵 03은 개발 완료**다. 2026-09-06 오너 요청으로 남은 F1~F10 실기 판정을
[오너 검증 #10](OWNER-ACTIONS.md#로드맵-03에서-이관한-검증)으로 이관했다.
[로드맵 04](roadmaps/roadmap_04.md)의 04-A~F 개발과 Linux 검증을 마쳤다. 상대 WB·히스토그램,
확대/팬·자르기/수평, 사진별 undo/redo·보정 복사, JPEG/PNG 일괄 출력·취소/실패 재시도를 제공한다.
전체 워크스페이스 LibRaw 385개/기본 327개와 후속 관련 검사, clippy/fmt/wasm/release를 확인했다.
실제 RAW 두 사진의 보정 복사·재시작·출력 release 표본은 1.11초·최대 RSS 약 456.36MiB였다.
[검증 근거](validation/basic-editing.md), [Windows 절차](guides/editing-owner-validation.md).
[로드맵 05](roadmaps/roadmap_05.md)의 05-A~E 개발·Linux 검증도 완료했다. 버전/환경·세션 진단,
Windows 로컬 패키징, 단축키/최소 창·빈 화면 안내를 제공한다. 05 완료 당시 전체 검사는
LibRaw 392개/기본 337개, 두 clippy/fmt/wasm/release 통과다. 실제 RAW 8회 반복은
5.061초·최대 RSS 526.66MiB·관측 GPU 139MiB, 2→8회 종료 RSS 증가 5.12MiB였다.
[베타 검증](validation/beta-readiness.md), [Windows 안내](guides/beta-guide.md).
[로드맵 06](roadmaps/roadmap_06.md)의 06-A~E 개발·Linux 검증도 완료했다. 결과 근거 검사,
외부 157개 Windows 계획 의존성 고지/원본과 실제 빌드 대조, 버전별 설치/복귀 도구·계약,
선형 sRGB 면적 평균 출력 축소와 출시 후보 안내를 제공한다. LibRaw 경로의 최초 환경
변경을 놓치던 빌드 캐시 감시도 고쳤다. 최신 전체 검사는 LibRaw 396개/기본 341개,
Python 16개, 두 clippy/fmt/wasm/release 및 PowerShell Linux 입력 검사가 통과했다.
실제 RAW 8회는 5.152초·최대 RSS 508.35MiB·관측 GPU 139MiB였다.
[06 검증](validation/release-candidate.md), [Windows 절차](guides/release-candidate.md).
Windows 실제 패키지/설치·실기·외부 고지/법률/지원 정책 판정은 별도이며 출시는 미준비다.
[로드맵 07](roadmaps/roadmap_07.md)은 진행 중이다. 07-A~C의 1024px 출력 타일·구도/축소 결합·PNG 행 기록과 관련 Linux 회귀를 구현했다. 기존 13개 출력 가능 코퍼스와 합성 60MP를 확인했으며 다음은 Lightroom 참고 UI 적용이다. [07 검증](validation/large-export-ui.md).
편집 payload는 PED1/PED2를 읽고 WB/구도는 PED3로 저장한다. 현재 DB는 v4이며 이행 전 백업을 남긴다.
[ADR-0028](adr/ADR-0028-기본-편집과-출력-계약.md). Windows 신규 기능의 실기 판정은 별도 대기다.
개발 진행과 오너 검증을 분리한다 ([ADR-0027](adr/ADR-0027-개발-로드맵과-오너-검증-분리.md)).

RAW 한 장을 GPU로 현상·편집하고 PNG로 출력하는 최소 경로가 구현되어 있다.
Phase 0은 기준 코퍼스의 기능·성능 검증을 마쳤고, Phase 1은 주요 구현과 E1/E3/E4/E5/E6,
E2a·E2b 및 E2c 측정 하네스를 갖췄다. **E2c 유채색 판정은 기준값 대기로 미완료**다.
Windows C1은 통과 보고 후 수치 미기록이며, 전체 UI 응답성·화면 색·출시 품질을
완료 처리한 것은 아니다. **로드맵 03-A의 저장 계약과 최소 카탈로그 구현·Linux 검증을 마쳤다**.
03-B의 소량 라이브러리를 studio에 연결했고 해당 Windows/Linux CI도 통과했다.
03-C의 XMP 보존 동기화·선별/검색·편집 썸네일과 촬영정보 추출·DB v2 이행을 구현했다.
촬영일·렌즈·ISO 검색까지 구현한 03-C의 Linux/Windows CI도 통과했다.
03-D는 디스크 썸네일 LRU·합성 1만 행 질의·백그라운드 GPU 현상·전체 썸네일 준비까지 연결했다.
03-D 3차에서 1600px 큰 프리뷰·별도 2GiB 캐시와 오래된 가시 요청 폐기를 연결했다.
03-D 정렬 확장과 03-E 원본 내용 확인·재연결·XMP 충돌 선택·백업 복원 UI를 구현했다.
03-E 당시 카탈로그는 v3였으며 04에서 v4로 확장했다. 이전 버전 이행 전 백업을 남긴다. Linux 전체 LibRaw 366개·기본 313개 검사와
별도 1만 행 규모 측정을 통과했다. 14개 질의 p95 최대 47.244ms, Worker 페이지 p95
40.764ms, 논리 썸네일 캐시 최대 25MiB였다. 실제 RAW 동시 작업의 최대 RSS 747.75MiB,
GPU 관측 최대 276MiB를 기록했다. **Windows 전체 UI·대량 자원·복구 종합 판정은 남았다.**
[검증](validation/library-completion.md), [Windows 실행/측정 절차](guides/library-owner-validation.md).
후속으로 2026-09-06 Windows 오너가 **“대부분 잘 되는것으로 확인되었다”**고 보고했다.
전반적인 정상 동작 확인을 반영했다. 확인한 항목·예외·실행 커밋·성능 수치는 미기록이므로
개별 F1~F10 통과로 확대하지 않는다 ([보고 기록](state/20260906_120644.md)).
2026-09-06 Windows 오너가 빌드·실행, 단일 사진 열기, 폴더 가져오기 정상 동작을 보고했다.
폴더 가져오기는 “매우 빠르다”는 체감 평가이며 사진 수·소요 시간·캐시 상태는 미기록이다.
기본 열기 보고는 [첫 기록](state/20260906_091033.md)에 남겼다. 이어 두 사진의 서로 다른
노출·별점 저장→정상 종료→재실행 후 각 값 유지도 오너가 확인했다
([저장·복원 보고](state/20260906_091405.md)). XMP 충돌·장애 복구·전체 시나리오 판정은 남았다.
**Sony α7 IV(ILCE-7M4) 오너 ARW의 파랑·보라 변색을 Linux에서 재현하고 수정했다.**
축소 YCC RAW에 이미 적용된 촬영 화이트밸런스를 다시 곱하던 오류였다. 디코더의 적용 완료
정보를 전달해 재적용을 막고 썸네일/큰 프리뷰 캐시 키를 v2로 갱신했다.
기본·실제 LibRaw/Vulkan 검사와 원본 PNG 비교를 확인했다. 2026-09-06 Windows 오너가
편집 화면의 보랏빛 해소를 확인했다. 다만 Sony에서만 썸네일보다 어둡고 회색이 낀 듯한
현상이 남는다고 보고했다. Linux에서 자동 밝기를 끈 LibRaw 기준 출력과 자체 출력은
거의 일치했지만 카메라 JPEG와 밝기·색감 차이는 남는다. 후속으로 선택적 **카메라 색감
맞추기**를 구현했다. Sony 표본의 미사용 영역 RGB MAE가 32.198→10.128로 줄었고
저장/복원·전체 PNG를 Linux에서 확인했다. 이후 Windows 오너가 여전히 회색 느낌을
보고했다. 후속 오너 확인에서 **‘카메라 색감 맞추기’를 누르면 많은 사진의 어두움이
카메라 프리뷰와 거의 비슷하게 개선되었다**고 보고했다. 다만 **촬영 원본부터 밝은
사진에서는 적용 후 오히려 과하게 밝아지는 문제**를 새로 보고했다. 편집기에서 노출을
올린 사진을 뜻하는지 물었고 오너가 촬영 원본의 밝기라고 명확히 했다.
**일반 장면의 개선은 부분 확인, 밝은 원본의 과도한 밝기는 미해결 장기 과제**로 구분한다.
밝은 문제 사진의 RAW·정확한 실행 커밋·전체 편집 값·PNG 비교는 미확보이며 원인은 미확정이다. 기본값은 기존 중립 현상이다. 제조사 프로파일 재현이나 E2c 정확도 통과가 아니다.
2026-09-06 [darktable 소스 조사](research/darktable-camera-rendering.md)에서 카메라 입력 보정과
선택적 기종 스타일의 분리, ILCE-7M4 기본 행렬 일치, 축소 YCC 비교 제한을 확인했다.
밝은 영역 채택 조건과 JPEG 근사의 학습/적용 위치 차이를 후속 후보로 남겼다.
제품 코드는 바꾸지 않았으며 darktable 실사진 현상 비교·새 밝은 문제 재현은 미실행이다.
후속 [M/S 분석 대조](research/darktable-camera-rendering.md#8-전달받은-ms-raw-분석과-우리-결함의-구분-2026-09-06-후속)에서
darktable의 축소 RAW 입력 미지원과 우리 앱의 맞추기 적용 후 밝기 문제를 별도로 유지했다.
M/S 형식만으로 과도한 밝기의 원인을 확정하지 않는다.
[검증 근거](validation/sony-ycc-color.md). 새 기능 `70b3d8c`의 [Linux CI](https://github.com/seniya/photo-editor-dev1/actions/runs/34005233025)는
기존 결제/한도 안내로 5잡 모두 step 실행 전 차단됐다. 기본 열기/저장 확인을 색 정확도 전체 판정으로 확대하지 않는다.
이전 색감 기능의 Linux 전체 범위 361개·기본 피처 studio/raw 42개 검사, 양쪽 clippy/fmt,
core wasm32와 release 빌드를 확인했다 ([실행 범위·중단 후 재검증](state/20260906_102425.md)).
[조사 과제](research/research-agenda.md#17-windows-편집-화면-파랑보라-변색-2026-09-06).

**개발은 Linux에서, 사용자 테스트(오너 테스트)는 Windows에서 진행한다.**
오너가 실행할 명령과 재현 절차는 Windows/PowerShell 기준으로 안내한다.
Linux 개발 환경의 테스트 통과와 Windows 오너 테스트 완료는 별도로 기록한다.
이 운영 방식은 2026-09-05 오너가 명시했다.
**2026-09-06 오너 요청으로 GitHub Linux/Windows CI를 모두 중단했다.**
필요한 빌드·테스트는 현재 Linux 개발 시스템에서 수행하고 Windows 검증은 오너 PC에서
진행한다. 다른 자동 검사 서비스로 대체하지 않는다. [ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md).
설정 변경 `7678ae5`의 [CI](https://github.com/seniya/photo-editor-dev1/actions/runs/34000170983)에서
Linux 5개 잡만 생성된 것을 확인했다. Linux 잡은 기존 결제/한도 안내로 실행 전 차단됐다.

---

## 1. 지금 되는 것 / 안 되는 것

### 된다

| 기능 | 어디서 | 비고 |
|---|---|---|
| 버전·환경·진단 기록 | `studio` | 커밋/피처·실제 GPU·경로, 최근 200건 미리보기 후 새 파일 저장 |
| RAW 열기 (11개 브랜드) | `crates/raw` | LibRaw 0.22.2를 소스에서 컴파일해 정적 링크 |
| 임베디드 프리뷰 추출 | `photo-raw::preview` | JPEG. 열기 체감을 좌우한다 |
| 베이어 방향성 데모자이킹 | `develop.wgsl` | 경계 폭 0.78px — 정답과 일치 |
| X-Trans 전용 데모자이킹 | `develop.wgsl` | 경계 폭 1.35px. 육안 판정 통과(E3) |
| 비CFA 입력 (linear DNG, Foveon) | `develop.wgsl` | 데모자이킹을 건너뛰는 별도 경로 |
| 노출·대비·섀도·하이라이트 | `photo-core::edit` | 모두 중립값에서 항등 |
| 선택적 카메라 색감 맞추기 | `studio`, `photo-core::camera_look` | JPEG 참조의 장면별 곡선을 RAW에 적용. DB/XMP·화면·PNG 공통. 오너: 많은 사진의 어두움 개선 확인. 촬영 원본부터 밝은 사진은 과도하게 밝아짐, 미해결 |
| 레벨 (블랙/화이트 포인트) | 〃 | |
| HSL 6밴드 | 〃 | 색상·채도·명도 |
| 하이라이트 여유 | 〃 | 화이트 레벨을 넘는 밝기를 담는다 |
| 이미지 방향 적용 | `photo-core::orientation` | 세로 촬영 |
| XMP 명세 변환 왕복 | `photo-core::xmp` | 왕복 후 현상 결과가 바이트 일치 |
| 폴더 가져오기·썸네일 그리드 | `apps/studio` | 100장 페이지·가시 행, 임베디드 JPEG와 센서 폴백 |
| 촬영정보·선별 검색 | `photo-catalog`, `studio` | 현지 날짜·ISO·렌즈·별점/플래그, 미수집/미보고 구분 |
| 편집 DB 저장·복원 | `photo-catalog`, `studio` | 전환 전 커밋·XMP 보존 병합/충돌·정상 종료 전 작업 마무리 |
| 창에 표시하고 편집 | `apps/studio` | egui + wgpu, 우리 GPU 디바이스를 공유 |
| JPEG/PNG 일괄 출력 | 〃 | 저장 스냅숏·직렬 큐·크기/품질·충돌/취소/실패 재시도, 작업 예산 초과 거부 |
| 상대 WB·히스토그램 | `photo-core`, `studio` | 촬영 WB 기준 조절·512px 이하 sRGB 표본, 세대/명세로 오래된 결과 폐기 |
| 확대/팬·자르기/수평 | `photo-core::geometry`, `studio` | 보기와 편집 분리·8방향 공통 구도, 비율 잠금 |
| 이력·보정 복사 | `studio`, `photo-core` | 사진별 세션 이력·현재 페이지 최대 100사진 그룹 적용, 버전 충돌 보존 |
| 라이브러리 정렬 | `photo-catalog`, `studio` | 파일명/촬영일/가져온 시간/별점, 누락 마지막·동점 고정 |
| 원본 내용 확인·재연결 | 〃 | 지연 SHA-256 일치 후보만 연결, 편집·ID 유지 |
| XMP 충돌 선택·카탈로그 복원 | 〃 | 이전 편집/원문 보존, 검증된 복원 사본을 새 경로에 공개 |
| 합성 프레임으로 성능 측정 | `develop --synthetic` | RAW 파일 없이 잰다 |

### 안 된다 (알고 있는 것)

| 못 하는 것 | 원인 | 다룬 곳 |
|---|---|---|
| Sony α7 IV 기본 현상의 카메라 색감 재현 | 카메라 색감 맞추기로 많은 사진 개선 확인. 촬영 원본부터 밝은 사진의 과도한 밝기는 미해결 장기 과제 | [검증](validation/sony-ycc-color.md) |
| Nikon Z8/Z9 **High Efficiency** 센서 현상 | 코퍼스 Z8 HE는 메타·JPEG 프리뷰만 가능, 센서 디코딩 불가 | [camera-matrix §3.1](validation/camera-matrix.md), [OWNER-ACTIONS #7](OWNER-ACTIONS.md) |
| Canon R5 Mark II 코퍼스의 **임베디드 프리뷰** | 현행 추출 결과는 JPEG 경로에서 사용 불가. H.265 분류와 추출 위치 재확인 예정 | [camera-matrix §3.2](validation/camera-matrix.md) |
| 손실 압축 DNG | libjpeg 미설치로 **미검증** (미지원 확정이 아니다) | [OWNER-ACTIONS #2](OWNER-ACTIONS.md) |
| 유채색 정확도 판정 (E2c) | 차트 기준값이 없다 | [OWNER-ACTIONS #9](OWNER-ACTIONS.md) |
| 대량 라이브러리의 전체 성능 판정 | Linux 1만 행/큐·캐시·RAW 동시 작업 표본 확인. Windows 전체 화면·자원 피크 실측 남음 | [오너 검증](OWNER-ACTIONS.md#로드맵-03에서-이관한-검증) |
| 로컬 보정 (브러시·그라디언트) | Phase 3 | |
| 색 그레이딩, 곡선 UI | 의도적으로 미루었다 | [research-agenda.md](research/research-agenda.md) |

---

## 2. 구조 지도

### 2.1 크레이트와 앱

```
crates/catalog photo-catalog SQLite 정본·식별·저장·백업 (studio 연결)
crates/core   photo-core   중립 데이터 모델, 편집 명세, 색 계산, XMP. GPU를 모른다
crates/raw    photo-raw    LibRaw 심(C ABI) + RawDecoder 트레이트. 추출만 한다
crates/gpu    photo-gpu    wgpu 컨텍스트, WGSL 셰이더, 타일링, 서피스

apps/studio          소량 라이브러리·비동기 열기·DB 편집 저장·내보내기 (egui)
apps/develop         CLI 현상 + 성능 측정 (--bench, --synthetic)
apps/preview         프리뷰 경로 실험
apps/colorcheck      색 정확도 측정 (E2a/E2b/E2c)
apps/qualitycheck    데모자이킹 화질 측정 (합성 참값 대조)
apps/highlightcheck  하이라이트 계조 측정 (Spearman 순위상관)
apps/raw_dump        RAW 메타데이터 진단
```

03-D 3차 Linux 관련 검증: catalog/studio의 LibRaw·실제 Vulkan 구성 **82개**, 기본 구성 **77개** 통과.
큰 프리뷰 JPEG/센서/보정·재열기·LRU·취소 세대·늦은 결과를 포함한다. 두 구성 clippy/fmt 통과.
전체 워크스페이스·릴리스 재빌드는 영향 범위를 고려해 생략했다. 코드 `bb609e9`의 [CI](https://github.com/seniya/photo-editor-dev1/actions/runs/33999806748)는 계정 결제/지출 한도 안내로
8잡 모두 실행 전에 실패했다. 해당 Windows 검사는 미실행 이력으로 남긴다.
이후 오너 요청으로 Linux/Windows CI를 모두 중단했다.
[오너 조치 #11](OWNER-ACTIONS.md#11-github-actions-계정-결제지출-한도-확인)은 조치 불필요로 종결했다. 계정 문제가 해소되어도 자동 재개하지 않는다.

이전 03-D 2차 Linux 검증: LibRaw·실제 Vulkan GPU·모든 타깃 포함 **336개**, 기본 피처 **286개** 통과.
카탈로그 39개·벤치마크 2개·studio 36개(LibRaw 구성)를 포함한다. fmt/clippy와 release 진단 빌드를 확인했다.
core wasm32는 03-C 변경에서 통과했고 03-D는 core를 바꾸지 않았다.
03-D 2차 커밋 `375873f`의 [CI 8개 잡](https://github.com/seniya/photo-editor-dev1/actions/runs/33971473546)은 모두 통과했다.
새 백그라운드 GPU 검사도 Vulkan/D3D12 CI에서 통과했다. 실제 Windows 오너 판정은 별도다. [촬영정보 근거](validation/capture-metadata.md),
[1만 행 질의: Linux p95 5.683~43.120ms](validation/library-benchmark.md),
[동시 GPU 표본: RSS 1210.99MiB, 관측 GPU 288MiB](validation/background-thumbnail.md).
GPU 관측값은 샘플링 하한이며 전체 프레임/전체 자원 상한 통과를 뜻하지 않는다.
기본 검사에서 surface 프로세스 종료 SIGSEGV 1건이 있었다. 검사별 GPU 수명 보완 후
별도 프로세스 10회와 두 전체 구성의 정상 종료를 확인했다. native 원인 스택은 미확보다.

### 2.2 데이터 흐름

```
RAW 파일
  └ LibRaw (추출기 역할만 — dcraw_process는 심 헤더에 없다)
      └ RawFrame  ← 중립 데이터 모델. 여기부터 LibRaw를 모른다
          └ wgpu 업로드 (타일 단위, 무복사)
              └ develop.wgsl
                  └ RGBA8 출력 → 화면 블릿 또는 PNG
```

타일링은 **개별 자원의 크기를 제한**한다. 전체 타일의 업로드·상주량까지 센서 크기와
무관한 것은 아니다. 현상 시간은 출력 픽셀 수 외에도 CFA·축소 배율·보정 내용에
의존하며 Phase 0의 약 1.1ms/MP를 전체 UI나 현재 모든 경로의 상수로 사용하지 않는다.
여기서 무복사는 일부 레이아웃의 CPU 타일 사본 제거를 뜻하며 LibRaw→RawFrame 복사나
CPU→GPU 전송 전체가 사라졌다는 뜻은 아니다.

### 2.3 현상 파이프라인 단계 순서

```
블랙 레벨 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 행렬 → 선택적 카메라 색감 곡선
  → 노출 → 레벨 → 톤 곡선 → HSL → 하이라이트 여유 → 색역 맞춤 → 감마
```

노출·레벨·톤·HSL·하이라이트 여유의 **사용자 보정은 중립값에서 항등**이다.
블랙 차감·WB·데모자이킹·색 변환·감마 등 기본 현상까지 항등이라는 뜻은 아니다. 이것이 회귀를 잡는 가장 강한 성질이다 —
값을 건드리지 않았는데 출력 바이트가 바뀌면 그 단계가 틀린 것이다.

---

## 3. 실측으로 확정된 사실

기존 실행 결과와 그 측정 조건을 적는다. 대량 임포트 환산처럼 추정인 값은 별도 표시한다.

### 3.1 성능 — Linux 코퍼스의 엔진·열기·메모리 기록

측정 환경: GTX 1070 / Vulkan / Linux Mint 22.3. 근거: [phase0-benchmark.md](validation/phase0-benchmark.md)

| 지표 | 목표 | 측정 조건별 기록 | 판정 |
|---|---|---|---|
| Phase 0 GPU 현상 p95 (UI 전체 지연 제외) | < 16ms | **2.50ms** | ✅ 6.4배 여유 |
| GPU 전체 보정 경로, 4K 목표 (E5) | < 16ms | **14.34ms** (코퍼스 12/12 통과) | ✅ |
| 50~51MP RAW CLI 열기 기록 | 60MP 목표 < 1.5s | **약 0.87~0.97s** (측정별 차이) | 코퍼스 통과, 60MP 실파일·Windows 화면 표시 별도 |
| GPU 메모리 피크 | < 2GB | **0.35GB** | ✅ |

Windows/D3D12 측정은 **통과 보고를 받았으나 수치가 아직 문서에 없다**
([OWNER-ACTIONS #4](OWNER-ACTIONS.md)).

`develop --bench`는 파라미터 갱신부터 GPU 완료 대기까지를 측정한다. 실제 입력·UI
합성·화면 표시 전체 지연은 이 수치에 포함되지 않는다. 과거 Windows D3D12 CI는
03-A에서 `WGPU_BACKEND=dx12` 강제와 실제 백엔드 확인을 보완한 뒤 통과했다.
2026-09-06부터 해당 CI 잡은 제거했다. Windows 백엔드 확인과 성능 수치는 오너 PC에서
검증·기록하며 과거 CI 통과로 현재 실기 검증을 대신하지 않는다.

성능에 대해 알아낸 비직관적 사실 둘.

1. **홀수 축소 배율이 3배 느리다.** 홀수 배율에서는 CFA 패리티가 픽셀마다 번갈아
   바뀌어 워프 안의 분기가 갈라진다. 베이어에만 있는 현상이고 X-Trans에는 없다
   (X-Trans의 균일 루프에는 사이트별 분기가 없다). → [§5.1](validation/phase0-benchmark.md)
2. **2D 블랙 패턴 조회가 1.65배 비싸다.** 그런데 대부분의 카메라는 패턴이 균일해서
   스칼라로 접을 수 있었다. → [§5.4](validation/phase0-benchmark.md)

### 3.2 색 — E2a·E2b 통과, E2c 대기

근거: [color-accuracy.md](validation/color-accuracy.md)

| 기준 | 목표 | 실측 | 판정 |
|---|---|---|---|
| E2a 중성 축 최대 C\*ab | < 2.0 | **1.73** (평균 0.72) | ✅ |
| E2b 그레이 램프 단조성 | 단조 감소 | 유지 | ✅ |
| E2c 유채색 평균 ΔE\*ab | < 3 | — | ⏸ 기준값 없음 |

E2c는 **기준값을 추측해 넣지 않는다.** 틀린 기준값으로 재면 하네스 자체가 무의미해지고,
그것이 맞는지 확인할 방법도 없다. 하네스는 기준값 파일을 주면 바로 쓰는 형태로
만들어 두었다.

색차는 CIE76 ΔE\*ab를 쓴다. ΔE00이 지각 균등성 면에서 낫지만 구현의 정확성을 공개
시험 데이터로 검증해야 하며, 검증되지 않은 색차는 **틀렸는지 알 수 없는 숫자**가 된다.

### 3.3 화질 — 데모자이킹

근거: [demosaic-quality.md](validation/demosaic-quality.md), [e3-visual-review.md](validation/e3-visual-review.md)

| 경로 | 경계 폭 | 정답 | 비고 |
|---|---|---|---|
| 베이어 (방향성) | **0.78px** | 0.78px | 일치 |
| X-Trans | **1.35px** | 0.78px | 1.7배 무르다. 개선 전 3.36px |

X-Trans는 수치상 베이어보다 무르지만 **육안 판정(E3)을 통과했다**(2026-09-05).
수치가 나쁘다고 화질이 나쁜 것은 아니며, 그래서 사람이 봐야 했다.

### 3.4 카메라 호환성 — 11개 브랜드 13개 파일

근거: [camera-matrix.md](validation/camera-matrix.md). 회귀 테스트가 코퍼스를 매번 검증한다.

코퍼스 13/13 파일에서 메타데이터, 12/13에서 센서 현상, CLI 프리뷰 경로에서 13/13
프리뷰를 얻었다. 프리뷰는 임베디드 11/센서 폴백 2다. 라이브러리 UI 구현 완료를 뜻하지
않으며, 코퍼스 부재 시 해당 테스트는 건너뛰므로 CI 전체에 실제 파일 검증을 보장하지 않는다.

### 3.5 프리뷰 준비 비용과 임포트 추정 (2026-09-05 측정 기록)

Phase 2의 전제가 되는 수치다. 한 장을 그리드에 올리는 데 드는 **실제 작업**만 잰
것이며 PNG 쓰기·DB·전체 해시·캐시 저장·UI 표시는 포함하지 않는다. 측정: `develop --preview --max-width 1600`, GTX 1070.

| 경로 | 파일 | 열기+디코딩+현상 |
|---|---|---|
| **임베디드 JPEG** | DJI FC6310 | 6.2ms |
| | Sony ILCE-1 (유효 50.1MP) | 11.9ms |
| | Nikon Z8 | 17.4ms |
| | Canon 5D Mark IV | 56.6ms |
| | Fujifilm X-T50 | 82.0ms |
| | Sigma SD1 Merrill | 106.3ms |
| **센서 경로** | Canon EOS R5 Mark II (CR3) | **547.8ms** |
| | Hasselblad CFV-50c (3FR) | **888.9ms** |

선택한 샘플 사이에는 수십 배 차이가 있다. 1만 장 직렬 합산은 임베디드 약 1~18분,
센서 약 1.5~2.5시간으로 **추정**된다. 실제 대량 임포트는 병렬 수·디스크·해시·캐시 쓰기를
포함해 다시 잰다. 해당 센서 경로 약 548ms 중 RAW 디코딩 약 536ms, 현상 약 10ms로
디코딩이 지배적이다. Canon 전체나 모든 CR3의 고정 비용으로 일반화하지 않는다.

---

## 4. 결정 색인 (ADR)

| # | 결정 | 한 줄 |
|---|---|---|
| [0001](adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md) | 개발 OS와 출시 타겟 | Linux에서 개발하고 Windows로 출시. CI 정책은 ADR-0025로 변경, Windows 오너 PC 검증 유지 |
| [0002](adr/ADR-0002-저장소-및-크레이트-구조.md) | 크레이트 구조 | core는 GPU를 모르고 raw는 LibRaw를 가둔다 |
| [0003](adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) | LibRaw 라이선스 | CDDL-1.0 수령 → 정적 링크 + 독점 상용 배포 가능. 금지 컴포넌트는 **매크로를 정의하지 않아** 켜질 수 없다 |
| [0004](adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md) | 디코더 추상화 | 좁은 C ABI 심. `dcraw_process()`가 헤더에 없어 호출 경로가 존재하지 않는다 |
| [0005](adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md) | 헤드리스 개발 | 창 없이 오프스크린 + 타일 단위. GPU가 없던 기간을 이것으로 건넜다 |
| [0006](adr/ADR-0006-Phase-1-착수-판정.md) | Phase 1 착수 | 조건부 Go. 조건 C1 = Windows D3D12 측정 |
| [0007](adr/ADR-0007-톤-매핑과-색역-맞춤-색상-보존-방식.md) | 톤·색역 | 확장 Reinhard. H=1에서 대수적으로 항등 |
| [0009](adr/ADR-0009-베이어-방향성-데모자이킹.md) | 베이어 데모자이킹 | 방향 적응. 경계 폭 3.41 → 0.78px |
| [0010](adr/ADR-0010-X-Trans-전용-데모자이킹.md) | X-Trans | 전용 경로. 베이어 커널을 재사용할 수 없다 |
| [0011](adr/ADR-0011-최소-UI-스택-선택.md) | UI 스택 | egui + wgpu. 우리 GPU 디바이스를 공유해 CPU 왕복이 없다 |
| [0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md) | Phase 2 진행과 저장·검증 | 채택. DB 정본 + XMP 동기화, 소량 완주 후 대량 확장, 단계별 Windows 오너 검증 |
| [0013](adr/ADR-0013-문서-분류와-경로-규칙.md) | 문서 분류·경로 | 목표·로드맵·설계·검증·가이드·연구·검토 분리, 기존 ADR/상태 식별자 유지 |
| [0014](adr/ADR-0014-카탈로그-저장과-복구-계약.md) | 카탈로그 저장·복구 | 별도 SQLite 크레이트, FULL 커밋, 버전 충돌, 안정 ID와 온라인 백업 |
| [0015](adr/ADR-0015-소량-라이브러리와-비동기-사진-전환.md) | 소량 UI·사진 전환 | 제한된 작업 큐, 전환 전 DB 커밋, XMP 최초 가져오기, 방향 표시 |
| [0016](adr/ADR-0016-XMP-원문-보존과-동기화.md) | XMP 보존과 동기화 | URI/원문 범위 파싱, 이전 문서 백업·버전 확인·중단 재시도 |
| [0017](adr/ADR-0017-촬영정보와-카탈로그-v2-이행.md) | 촬영정보·DB v2 | EXIF 원문 시각/오프셋, 현지 날짜 검색, 백업 후 이행 |
| [0018](adr/ADR-0018-디스크-썸네일-캐시와-대량-측정.md) | 디스크 캐시·대량 측정 | 정본과 별도 SQLite LRU·1GiB 페이지 상한·합성 질의 구분 |
| [0019](adr/ADR-0019-백그라운드-GPU-썸네일과-전체-준비.md) | 백그라운드 GPU·전체 준비 | 작업 디바이스·작은 결과 큐·100 ID 페이지·취소/실패 집계 |
| [0020](adr/ADR-0020-개발-시간-기록과-검증-범위.md) | 개발 시간·검증 범위 | 단계별 시간, 변경에 맞는 로컬 검사 |
| [0021](adr/ADR-0021-큰-프리뷰-캐시와-가시-요청-폐기.md) | 큰 프리뷰·요청 폐기 | 1600px·별도 2GiB LRU, 작업 전후 세대 검사 |
| [0022](adr/ADR-0022-Windows-CI-중단과-오너-PC-검증.md) | Windows CI 중단 | 당시 Linux CI 유지 결정은 ADR-0025로 대체, Windows 오너 검증 유지 |
| [0023](adr/ADR-0023-촬영-WB-적용-상태와-캐시-무효화.md) | 촬영 WB 적용 상태 | 원래 계수 보존·재적용 방지, 현상 캐시 v2 |
| [0024](adr/ADR-0024-선택적-카메라-색감-근사.md) | 선택적 카메라 색감 근사 | 장면별 RGB 곡선·PED2/XMP 저장, 기존 중립 현상 유지 |
| [0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md) | CI 전체 중단 | 필요한 검사는 현재 Linux 시스템에서 실행, Windows 오너 검증 유지 |
| [0026](adr/ADR-0026-라이브러리-정렬과-안전한-복구.md) | 정렬·안전한 복구 | v3, 지연 내용 증거·명시적 XMP 선택·새 카탈로그 복원, 측정 범위 분리 |
| [0027](adr/ADR-0027-개발-로드맵과-오너-검증-분리.md) | 개발·오너 검증 분리 | 03 개발 완료, F1~F10 오너 이관, 04 기능·Linux 검증 계획 |
| [0028](adr/ADR-0028-기본-편집과-출력-계약.md) | 기본 편집·출력 계약 | 상대 WB·공통 구도·PED3/v4·세션 이력·직렬 출력 |
| [0029](adr/ADR-0029-베타-진단과-로컬-패키징.md) | 베타 진단·로컬 패키징 | 제한된 세션 기록·선택 저장·Windows 오너 묶음·반복 자원 기준 |
| [0030](adr/ADR-0030-출시-근거와-검증된-버전-폴더.md) | 출시 근거·고지·버전별 설치 | Windows 결과 분리·원문/소스·실제 실행본 대조·기존 버전/DB 보존 |
| [0031](adr/ADR-0031-출력-축소의-선형-면적-평균.md) | 출력 축소 화질 | 선형 sRGB 면적 평균·투명 경계·비정수 축소·행별 취소 |

ADR-0008은 결번이다.

---

## 5. 열려 있는 것

### 5.1 오너 조치 — [OWNER-ACTIONS.md](OWNER-ACTIONS.md)

| # | 항목 | 상태 |
|---|---|---|
| 4 | Windows D3D12 측정 | 통과 보고를 받았으나 **수치 미기록** |
| 9 | SpyderCHECKR 기준값 | E2c를 막고 있다 |
| 2 | libjpeg 설치 | 손실 압축 DNG 검증 |
| 5 | LibRaw 소스 공개 호스팅 | 첫 배포 전 (CDDL 3.1 이행) |
| 6 | 변호사 검토 | 상용 배포 전 |
| 7 | Nikon HE 대응 방침 | 결정 필요 |
| 10 | Windows 단계별 오너 테스트 | 기능 산출물 준비에 맞춰 실행·기록 |
| 14 | Windows 06 설치/복귀·축소·출시 정책 | 개발 완료와 분리, 실제 패키지/지원 정책 판정 대기 |
| 11 | GitHub Actions 결제/지출 한도 | CI 전체 중단으로 조치 불필요·종결. 결제 문제 해결 판정은 아님 |

### 5.2 외부 코퍼스 확보의 제약

2026-09-05 이전 측정에서 `raw.pixls.us` 연결 타임아웃이 보고되었다. 이는 당시
관측이며 현재 장애 지속 여부나 서버 측 원인을 확정하지 않는다. 이번 문서 점검에서는
외부 호스트를 재측정하지 않았다. 로컬에는 코퍼스 13개 파일이 있고, `--synthetic`과
`docs/images/e3/`로 일부 검증을 외부 다운로드와 독립적으로 수행할 수 있다.

### 5.3 미결정 (제품)

제품명·브랜딩이 미정이며 여기에 **XMP 네임스페이스 URI가 묶여 있다.** 배포 후에는
호환성 이행 없이 바꿀 수 없으므로 출시 전 확정이 필요하다([xmp-compatibility.md §3.1](design/xmp-compatibility.md)).

### 5.4 채택한 다음 설계와 현재 구현의 차이

[ADR-0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md)는 **Accepted**다.
[로드맵 03](roadmaps/roadmap_03.md)의 DB 정본 + XMP 동기화와 03-A~E 개발은 완료했다.
F1~F10의 남은 실기 판정은 OWNER-ACTIONS #10으로 이관했다. 03-A의 [저장 계약과 예산](design/catalog-storage.md)을 작성하고 최소 DB API를 구현했다.

현재 studio의 편집 정본은 **SQLite**다. 기존 XMP는 첫 등록 때만 가져오고 원문 기준을 보관한다.
외부 XMP는 구조·네임스페이스 검증 후 소유 속성만 교체하며 이전 원문을 백업한다.
별점·플래그·라벨과 이름/경로·카메라·선별 검색, 버전별 편집 썸네일을 연결했다.
촬영일·렌즈·ISO 메타데이터/질의와 기존 v1 DB의 백업 후 v2 이행도 연결했다. 판독 실패/없는 사이드카에서
이전 사진 값이 이어지는 경로를 제거했고, 정상 전환·종료는 편집 커밋 응답을 기다린다.

256px 결과는 별도 SQLite 디스크 캐시에 LRU로 보관한다. 주 파일 1GiB 상한·체크섬/원본/버전 검사를
연결했고 캐시 실패는 정본 작업과 분리한다. 전체 썸네일 준비는 100 ID 페이지·취소·실패 집계로 연결했다.
RAW 디코딩·카탈로그·캐시 파일·폴더 탐색·센서 썸네일 GPU 현상은 작업 스레드에서 수행한다.
현상 화면 사진의 GPU 업로드·파일 대화상자는 UI 스레드에서 처리한다. JPEG/PNG 출력은
04에서 작업 스레드의 직렬 큐로 옮겼고 사진/타일 사이와 파일 공개 전에 취소를 확인한다.
큰 프리뷰는 라이브러리 카드에서 요청하며 저장된 보정 결과 또는 출처를 표시한 카메라 JPEG를 제공한다.
별도 `.preview-cache.sqlite`는 2GiB LRU이고 최대 1600px다. 가시 요청과 프리뷰를 세대별로 폐기한다.
정렬 확장·재연결/복원 UI를 구현했고 v3 이행/복구와 Linux 자원 표본을 확인했다.
Windows 전체 자원 피크 판정은 남았다. Linux 헤드리스 측정은 실제 창의 조작·지연과 별도다. egui 가시 행/실제 텍스처 구성과
GPU 표시 픽셀은 헤드리스로 검증했다. Windows 빌드·실행·단일/폴더 가져오기는 오너 정상
동작 보고를 받았으며 두 사진의 노출·별점 저장과 정상 종료 후 재실행 복원도 확인했다.
Windows 표시 색·전체 UI 지연과 03-B~E 종합 시나리오 판정은 미완료다.
[정렬/복구/측정 도구](guides/library-owner-validation.md)를 준비했으며 오너의 전반적 정상 보고를 받았으며 세부 항목/수치 판정은 남았다.
이 오너 판정은 로드맵 03 개발 완료와 분리하며 로드맵 04·05·06도 개발 완료했으며 다음 개발은 로드맵 07을 따른다.
E3는 기록된 Fujifilm 크롭의 오너 판정 범위로 유지한다.
문서 역할과 현재 기준은 [문서 안내](README.md), 정합성 수정 내역은
[점검 보고서](reviews/20260905-documentation-audit.md)를 참고한다.

---

## 6. 재현 방법

아래는 **Linux 개발 검증** 명령이다. Windows 오너 실행 절차는 [RUN](guides/run-studio.md)에 있다.

```bash
# 빌드 전제 — LibRaw를 vendor/ 아래에 빌드한다
./scripts/build-libraw.sh

# 실제 GPU와 studio 내부의 LibRaw 경로까지 검증
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw

# 기본 피처 경로
cargo test --workspace

# 로컬 정적 검사
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features studio/libraw,photo-raw/libraw -- -D warnings

# 성능 측정 (RAW 파일 불필요)
cargo run --release -p develop --features libraw -- \
    --synthetic 8660x5784 --max-width 1600 --bench 50

# UI 띄우기
cargo run --release -p studio --features libraw
```

**피처 두 갈래를 모두 확인해야 한다.** `--features libraw` 없이도 워크스페이스가
빌드되어야 하며, 실제로 이 규칙을 어긴 커밋을 CI가 잡은 적이 있다.

Windows에서 백엔드를 고르려면 `$env:WGPU_BACKEND = "dx12"`. 자세한 사항은
[run-studio.md](guides/run-studio.md).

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
([phase0-benchmark §10](validation/phase0-benchmark.md)).

---

## 8. 이 프로젝트가 일하는 방식

2026-09-06부터 [작업 시간·검증 범위](guides/development-timing.md)를 적용한다.
시간은 state에 기록하며 문서·주석 변경의 로컬 코드 테스트는 생략한다.
작은 기능 수정은 관련 검사부터, 저장·GPU·동시성 등은 영향 범위에 맞춰 검증한다.
CI는 중단하고 현재 Linux 시스템에서 범위별로 검증한다 ([ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md)).
[첫 시간 조사](validation/development-timing.md)의 10분 56초는 과거 CI 한 표본이다.
순수 모델 추론 비율은 미측정이다. [ADR-0020](adr/ADR-0020-개발-시간-기록과-검증-범위.md).

문서에 반복해서 나타나는 규칙을 명시해 둔다.

1. **먼저 재고, 측정이 계획과 어긋나면 계획을 고친다.** 실제로 로드맵 항목 셋이
   측정 때문에 의미가 바뀌었다 — B2의 합성 중성 실험은 렌더링 범위 문제였고, B3는
   HSL 이전 휘도 전용 단계에서 항등이었으며, C4의 절반은 베이어에서 원리적으로 불가능하다.
2. **부정적 결과를 보존한다.** 실패한 시도는 이유와 함께 남긴다. 남기지 않으면
   누군가 같은 것을 다시 시도한다. → [research-agenda.md](research/research-agenda.md)
3. **기준값을 추측하지 않는다.** 검증할 수 없는 숫자로 재면 하네스가 무의미해진다.
4. **위험한 것을 먼저 한다.** 배선보다 셰이더 수학을 먼저 맞춘다.
5. **코퍼스 바이트 비교가 최종 회귀 방어선이다.** 단위 테스트가 놓친 결함 둘을
   이것이 잡았다.
