# 로드맵120 잔여 개발 검증 (D1~D3)

> 2026-09-23 · Linux Mint 22.3, GTX 1070(Vulkan, NVIDIA 535) · 브랜치 `followup/roadmap-108-116`
> 계획·결과: [roadmap_120](../roadmaps/roadmap_120.md) · 결정: [ADR-0119](../adr/ADR-0119-CFA-색별-블랙-패턴-접기.md)

Linux 개발 환경 결과다. Windows 판정·CI·대체 runner는 없다([오너 77](../OWNER-ACTIONS.md#77-로드맵120-windows-dji-nr-응답)).

## D1 사전 설정 이동과 격자

- `catalog_bundle::tests::preset_raster_grids_travel_with_bundle`: 편집은 참조하지 않고 사전 설정만 참조하는 격자
  1개(원본 미사용 1)를 번들 → 새 디렉터리 복원. 복원 사전 설정의 `raster_ids`가 같은 주소, 격자 바이트 동일,
  사전 설정 보존 집합으로 미사용 0, 적용 명세 누락 0·저장 성공, 참조 기반 정리 0개. 통과.
- 결론: 번들은 `Catalog::backup`으로 DB 전체를 싣으므로 격자가 동반된다. 동반 구현은 필요 없다.

## D2 DJI 조밀 조건

`source_roundtrip_probe`에 배율·활성 영역을 출력하게 했다(`dji-probe.log`): Sony 표본 4624×3080, DJI 5472×3648
모두 `scale=4`. 새 `detail_tests::real_raw_denoise_stage_probe`(release, GPU 완료까지, 12회 p50):

| 경우 | 수정 전 p50 ms | 수정 후 p50/p95 ms |
|---|---:|---:|
| DJI 한 타일 NR 전체 | 72.598 | 41.010 / 48.427 |
| DJI 한 타일·균일 블랙으로 바꾼 센서 | 39.891 | 39.801 / 39.971 |
| DJI `OpenPhoto` NR 전체 | 72.727 | 40.602 / 40.993 |
| DJI `OpenPhoto` NR 끔 | 3.179 | 1.471 / 1.502 |
| Sony(NoCfa) `OpenPhoto` NR 전체 | 18.859 | 12.718 / 13.943 |

- 합성 20MP `detail_stage_cost_probe`(`DETAIL_PROBE_SCALE=4`): 전체 41.5ms, 노이즈만 9.5ms, NR 끔 1.4ms.
  배율 5는 26.5/4.6/3.5ms. DJI는 접은 뒤 합성과 같다.
- Sony 표본은 CFA가 없는 파일이라 데모자이킹 비교 기준이 아니다. 119의 "DJI가 조밀로 남는다"는 추정은 틀렸다.
- 픽셀: `develop::tests::cfa_black_fold_matches_positional_pixels` — 두 패턴(DJI 값, 채널별 보정이 있는 값) ×
  RGBA8/선형 × (기본, 배율 2·노출·NR·선명화)에서 접기/위치 조회 바이트 동일. 판정 검사
  `cfa_black_fold_accepts_only_color_determined_patterns`(4x4 접기, 두 녹색 다름·1x3·NoCfa·2^24 초과 거부, 비용 모델).

## D3 격자 이력 크기(합성)

`mask_grids::tests::raster_history_growth_probe`(release, 1024×683, 101단계 누적, 결정적 LCG):

| 획 | 1/10/50/101단계 바이트 | 최대 | 101단계 합 | 100사진 |
|---|---|---:|---:|---:|
| 부드러운 큰 브러시(반경 0.05~0.12, 경도 0.2) | 45,613 / 226,602 / 294,537 / 117,971 | 319,863 | 22,974,804 | 2.30GB |
| 작은 단단한 브러시(0.01~0.03, 0.9) | 11,777 / 25,272 / 42,847 / 32,274 | 44,766 | 3,601,001 | 0.36GB |
| 지우기 섞음(0.02~0.08, 0.5, 4단계마다 지우기) | 23,388 / 104,953 / 231,150 / 195,640 | 254,256 | 19,160,456 | 1.92GB |
| 무작위 최악(RLE 이득 없음) | 704,868 | — | 71,191,668 | 7.12GB |

같은 격자를 Python `zlib`(수준 6)으로 비교(원 격자 699,392B):

| 획·단계 | RLE | deflate | 행 예측+deflate | 직전 격자 차분+deflate |
|---|---:|---:|---:|---:|
| 부드러운 50 | 294,537 | 187,227 | 119,180 | 8,038 |
| 부드러운 101 | 117,971 | 75,868 | 54,276 | 4,540 |
| 단단한 50 | 42,847 | 36,690 | 42,902 | 4,036 |
| 지우기 50 | 231,150 | 164,797 | 111,037 | 16,952 |

- 부드러운 경계는 인접 칸 값이 조금씩 달라 PackBits가 원값 묶음이 된다. 차분 저장은 이력 사슬·정리 규칙을 바꾸고
  내용 주소 정의와 DB 이행이 필요해 이번에는 구현하지 않았다(research-agenda).

## 범위 검사

- `cargo test -p photo-gpu`: 첫 실행에서 `concurrent_context`가 10분 넘게 CPU 100%로 멈췄다. 9월 5일부터 남아
  있던 `surface` 검사 프로세스 6개(이전 세션 잔여)를 종료한 뒤 단독 7.13초, 크레이트 전체 통과(56+2+57+5).
  원인은 확정하지 못했다(잔여 프로세스와의 GPU 경합 추정).
- 워크스페이스 기본 **882 통과**(35.1초), LibRaw **960 통과**(76.9초). 두 구성 `clippy --workspace --all-targets -D warnings` 0, fmt.
- core 크레이트는 바뀌지 않아 wasm32 검사는 생략했다. 로그: `target/task-timing/roadmap-120/`.
