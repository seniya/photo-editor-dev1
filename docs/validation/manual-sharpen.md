# 수동 선명화 검증

2026-09-12 Linux 개발 · GTX 1070/Vulkan. 로드맵 31의 검증 근거이며 Windows/D3D12 판정은
[오너 #39](../OWNER-ACTIONS.md)에 대기한다. [결정](../adr/ADR-0059-수동-선명화와-제한된-원본-반경.md),
[Windows 절차](../guides/manual-sharpen.md).

## 구현과 독립 기준

강도 0~2, 정수 원본 반경 1~3, 선형 휘도 문턱값 0~0.2를 제공한다. 노이즈 감소 뒤의
2차원 tent 평균과 중심 차이에 soft threshold/강도·±0.1 변화량 상한을 적용한다.
같은 변화량을 RGB에 더하며 필터 단계에서 클리핑하지 않는다. 강도 0은 이전 계산을 유지한다.
렌즈 역매핑/리샘플·톤·출력 축소 이전의 원본 좌표 필터다. CFA+노이즈+최대 반경 halo는 8이다.

독립 f64 CPU 검사에서 범위/비유한 값·분수 반경 거부, 구버전 중립, 정밀/XMP 정확 왕복,
명시적 복사와 사전 설정의 대상 보존이 통과했다. 강도 2/문턱 0의 합성 노이즈 MSE 비율은
반경 1/2/3에서 **6.900 / 8.725 / 8.861**이었다. 문턱 0.02는 해당 표본의 추가 증폭을 막았다
(비율 1). 경계 변화는 ±0.1 이하이며 테두리를 제거한다는 뜻은 아니다. CPU 표본 5.52ms는
작은 합성 검사 비용이며 실제 이미지의 처리 시간이 아니다.

실제 GPU 검사는 CPU 허용 오차 1/255, 중립 바이트 동일, 반경 1/2/3·렌즈/축소·타일,
Bayer/X-Trans 최대 반경과 노이즈 결합을 포함한다. 최종 셰이더의 develop **53개** 및
방향/배치 **5개**가 통과했다. 초기 셰이더의 다섯 인라인 호출은 동적 공통 루프로 합쳤으며
혼합 순서를 유지했다. 신규 전체 이미지 중간 버퍼 없이 기존 논리 예산으로 할당 전에 검사한다.

## 저장·작업 흐름

PED6의 구버전 중립/절단·재중첩·NaN/정규 표현 검사, 관계형 schema 이행·재시작·신구 DB
백업/복구·XMP 비소유 보존을 확인했다. 44개 정밀 값, 숫자/재현 v5와 v1~4 이행, workspace v7의
명시적 복사 선택 복원, 단독 선명화 복사·일괄 부분 실패/후속 편집/undo 보호를 검사했다.
선명화 단독 편집의 중립 판정 누락과 일괄 변경 그룹 표시 누락은 수정하고 회귀로 보존했다.
숫자/재현의 구버전 검사는 현재 허용 실행본 표식 아래에서 형식 버전을 이행한 검사다. 기존
Git revision·OS/arch·LibRaw 피처 일치 검사는 유지하며, 다른 실행본 기록의 교차 사용은 보장하지 않는다.
DB/XMP의 구버전 기본값 해석과 이 실행본 검사는 구분한다.

기본 구성의 합산 검사 범위는 **551개**, LibRaw 구성은 **618개**다. 전체 실행에서 실패한
기대값/셰이더 문제를 수정한 뒤 영향받는 범위를 재검사한 합산이며, 한 번의 전체 성공 숫자가
아니다. 기본 studio **219개**, LibRaw studio **239개**가 최종 통과했다. 통과한 다른 crate를
새 근거 없이 반복하지 않았다. 두 clippy·fmt·core wasm과 doc-test도 통과했다.

초기 LibRaw 병렬 실행은 약 22GiB RSS와 worker 시간 제한 실패로 중단했다. 수정 후 studio는
`--test-threads=1`로 통과했다. 이 실패/중단 시간도 state와 research에 남겼다. CI 실행은 없다.

## 응답성과 한계

DJI, 강도 0.12345679·반경 3·문턱 0.06, 노이즈 감소 해제의 타깃 재사용 40회 중 처음 10회를
제외한 30회에서 p95 **10.996ms**였다. scale 28, **195×130** 내부 출력, 상주 타깃 39,995,928바이트다.
이 값은 매우 낮은 맞춤 해상도에서 얻은 GPU 현상 구간이며 전체 창/Windows 지연이 아니다.
100%/원본 출력은 같은 저해상도로 바꾸지 않는다. 강한 필터 결합은 원본 출력이 매우 느릴 수 있다.

첫 p95 35.162ms(456×304), 다음 19.807ms(273×182)는 실패다. 표본 비용의 최종 여유를
6배로 높여 위 수치를 얻었다. 낮은 맞춤 해상도의 문제를 해결했다고 주장하지 않는다.
선형 중간 패스/분리 필터의 성능 개선과 통제 고ISO 품질 판정은 research에서 추적한다.

## 실제 RAW와 화면

기존 중립 사전 설정/곡선/재현 코퍼스 13종과 Nikon HE 거부를 확인했다. 이전
`target/o17-corpus` PNG **36개가 바이트까지 동일**했다. 같은 로그의 중립 타깃 재사용 120회는 scale 10·547×364에서 현상 p95 1.006ms,
재현 비교 p95 1.044ms였다. 중립 코퍼스 최대 RSS는 590.55MiB였다.
하네스 47.84초이며 선명화 활성
코퍼스의 비용과는 구분한다. 활성 선명화/60MP 결과는 아래와 같다.

| 창/배율 | 일반 그룹 | 정밀 그룹 |
|---|---|---|
| 1440×900 100% | [화면](../images/manual-sharpen/sharpen-1440x900-1.png) | [정밀](../images/manual-sharpen/sharpen-precision-1440x900-1.png) |
| 800×600 100% | [화면](../images/manual-sharpen/sharpen-800x600-1.png) | [정밀](../images/manual-sharpen/sharpen-precision-800x600-1.png) |
| 800×600 150% | [화면](../images/manual-sharpen/sharpen-800x600-1.5.png) | [정밀](../images/manual-sharpen/sharpen-precision-800x600-1.5.png) |
| 800×600 200% | [화면](../images/manual-sharpen/sharpen-800x600-2.png) | [정밀](../images/manual-sharpen/sharpen-precision-800x600-2.png) |

그룹 포인터/초기화 검사가 세 배율에서 통과했다. 정밀 입력·키보드 붙여넣기·undo는 공통
검사 경로를 사용하며 Windows 실제 입력/품질을 대신하지 않는다.

## 재현 명령

Linux 개발 시스템에서 실행한다. 큰 하네스는 별도 release 실행 파일을 준비한 뒤 순차 실행하여
빌드 시간과 측정을 분리했다. 로그는 `target/task-timing/roadmap31/`에 보존한다.

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw -- --test-threads=1
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace -- --test-threads=1
cargo clippy --workspace --all-targets --features studio/libraw,photo-raw/libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo test --release -p studio --features libraw --no-run
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw sharpen_tests::sharpen_preview_performance -- --exact --ignored --nocapture --test-threads=1
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw sharpen_tests::sharpen_corpus_replay -- --exact --ignored --nocapture --test-threads=1
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw sharpen_tests::sharpen_60mp_probe -- --exact --ignored --nocapture --test-threads=1
```

화면은 `PHOTO_UI_CAPTURE_WORKSPACE=sharpen` 또는 `sharpen-precision`으로
`screenshot_tests::capture_workspaces`를 명시 실행한다. `PHOTO_UI_CAPTURE_DIR`는 절대 경로를
사용한다. `cargo test`는 패키지 디렉터리에서 실행되므로 상대 경로를 쓰면 저장소 루트의
`docs/images/`와 다른 위치에 생성될 수 있다. 일반 화면은 release, 정밀 화면은 표시 fixture
수정 후 debug 하네스로 생성했으며 제품 UI 구성은 같다.

## 활성 원본/60MP 결과

노이즈 `[0.3,0.4,0.6]`·선명화 `[0.8,2,0.01]`·렌즈/구도 결합으로 실제 **13종**이 통과했고
기존 Nikon HE 한 파일은 디코더 거부를 유지했다. 각 RAW의 직접/DB 재시작/XMP/별도 카탈로그
재현 명세가 정확히 같음을 검사했다. 전 파일을 원본 해상도로 현상한 뒤 320px의 TIFF/PNG/JPEG를
검증했다. DJI는 네 경로에서 세 파일의 바이트도 비교했다. 총 **48개 출력**이며 다른 12종은
중복 현상을 피하도록 동일 명세를 먼저 확인하고 경로 하나에서 세 형식을 출력했다.
원본 해시가 보존됐고 코퍼스 프로세스 경과는 **56:55.70**, 최대 RSS **1186.91MiB**였다.
이 시간은 사용자 단일 사진 출력 시간이 아니라 디코딩/복사/해시/재현/반복 출력 전체 비용이다.

합성 단색 60MP에서는 노이즈와 최대 선명화 반경 3을 켜고 렌즈/구도 유무·TIFF 원본/1600px
네 출력을 검증했다. 실제 60MP 카메라의 질감 판정을 대신하지 않는다. 프로세스 경과
**0:18.67**, 최대 RSS **1076.18MiB**였다.

```text
tiff60 lens=false render_seconds=2.377
tiff60 lens=false edge=0 size=(6000, 10000) write_seconds=4.990 bytes=360080822
tiff60 lens=false edge=1600 size=(960, 1600) write_seconds=1.336 bytes=9229622
tiff60 lens=true render_seconds=5.781
tiff60 lens=true edge=0 size=(4420, 7367) write_seconds=2.830 bytes=195432598
tiff60 lens=true edge=1600 size=(960, 1600) write_seconds=0.922 bytes=9229622
```

최종 측정 실행 파일은 마지막 현상 수학·맞춤 예산·코퍼스 하네스로 빌드했다. 이후 변경한
PED6 오류 문구와 주석·정밀 캡처 표시 fixture는 현상/출력 계산을 바꾸지 않아 같은 비용 큰
검사를 다시 실행하지 않았다. Windows 품질·실제 창 지연과 장치/파일시스템 판정은 대기다.
