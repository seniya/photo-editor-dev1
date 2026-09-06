# Sony α7 IV 축소 YCC RAW의 파랑·보라 변색

2026-09-06 · 수정 코드 `de1b26b` · Linux 개발 재현·수정 확인 / Windows 수정본 오너 확인 대기.
[ADR-0023](../adr/ADR-0023-촬영-WB-적용-상태와-캐시-무효화.md).

## 입력과 원인

오너 제공 `assets/test-raw/Sony_A4_owner_sample.ARW`의 모델은 **Sony ILCE-7M4**다.
SHA256: `c3d94785ba0e63460bb27216efcdc86c9d1c5f8c8e69c26f8681970632ae7bdc`.
기존 공개 13장 코퍼스와 별도다. 사진과 파생 PNG는 Git에 넣지 않는다.

LibRaw 0.22.2의 `sony_ycbcr_load_raw()` 경로이며 디코딩 후 4채널 저장 버퍼의
앞 RGB 3채널이 유효하다. CFA 없음, 유효 영역 4624×3080, 블랙 1024/화이트 17536이다.
촬영 WB는 `[1692, 1024, 2622, 1024]`이고 녹색 정규화 시 R 1.65234375/B 2.560546875다.
이미 WB가 적용된 픽셀에 이 값을 다시 곱해 변색됐다.

LibRaw 소스 근거(고정된 0.22.2):

- `src/utils/open.cpp`: Sony YCC에 `LIBRAW_ASWB_APPLIED | LIBRAW_ASWB_SONY` 설정.
- `libraw/libraw_const.h`: APPLIED=1, SONY=32.
- `src/postprocessing/postprocessing_utils_dcrdefs.cpp`: 촬영 WB 사용 시 적용 완료 입력은 승수를 1로 둠.
- `src/decoders/sonycc.cpp`: YCC→RGB 변환과 디코딩 후 블랙/화이트 레벨 설정.

수정은 이 의미를 자체 파이프라인에 전달한다. LibRaw의 전체 현상 API는 호출하지 않는다.
`raw_dump`는 원래 WB, 적용 완료 여부, 실제 적용할 WB를 따로 표시한다.

## Linux 결과

환경: GTX 1070 / Vulkan / 하드웨어 GPU, LibRaw 0.22.2.
중립 편집의 `develop --max-width 1600`으로 같은 입력을 수정 전후 비교했다.

| 출력 | 크기 | 평균 R/G/B | 평균 B/G |
|---|---|---|---|
| 수정 전 자체 현상 | 1541×1026 | 97.58 / 33.23 / 108.56 | 3.267 |
| 수정 후 자체 현상 | 1541×1026 | 74.44 / 63.41 / 62.60 | 0.987 |
| 카메라 JPEG | 1616×1080 | 128.14 / 88.54 / 72.70 | 0.821 |
| 수정 후 화면 배율 정책 (`--display-target 1600`) | 2312×1540 | 74.44 / 63.39 / 62.58 | 0.987 |
| 수정 후 전체 해상도 PNG | 4624×3080 | 74.44 / 63.39 / 62.57 | 0.987 |

평균은 Pillow ImageStat의 전체 RGB 평균이다. 구도·톤·해상도가 달라 차트 색 정확도
지표로 쓰지 않는다. 실제 PNG 육안 비교에서 강한 보라 변색 해소를 확인했으며,
카메라 JPEG보다 어둡고 톤이 다른 부분은 남는다. E2c 정확도 통과를 뜻하지 않는다.
화면 배율 검사는 헤드리스 엔진 경로로 Windows 창 표시 자체의 검증은 아니다.

자동 검증은 WB 적용 완료/미적용 합성 RGB·베이어 GPU 산술, 촬영/기준 WB 폴백,
Sony YCC 실파일 플래그·원래 계수 보존, 기존 Sony α1 미적용 경로와 C/Rust ABI를 포함한다.
캐시 테스트는 v1을 재열어도 v2로 재사용되지 않고 정본 편집/원본이 유지되는지 확인한다.
전체 실행 범위와 실패 후 재검증은 [작업 기록](../state/20260906_092704.md)에 남긴다.

## Windows 재확인

앱을 종료한 뒤 프로젝트 폴더의 PowerShell에서 실행한다.

```powershell
git pull --ff-only
$env:WGPU_BACKEND = "dx12"
cargo run --release -p studio --features libraw
```

같은 Sony 사진을 편집 모드로 열어 파랑·보라 변색 해소를 확인하고 PNG도 한 장
내보내 비교한다. 기존 보정/별점은 유지돼야 한다. v2 캐시는 자동 생성되며 DB/XMP를
지우지 않는다. 카메라 JPEG와 밝기·톤까지 완전히 같아야 하는 검사는 아니다.
수정 커밋·실제 GPU/백엔드·결과를 기록한다. Windows CI는 실행하지 않는다.
