# 후속 RAW·렌즈·GPU 지원 조사 (113)

2026-09-20 Linux. 이번 조사로 지원 기종이나 장치를 확대하지 않는다.

## 실제 Canon 코퍼스

`Canon_EOS_R5m2_CRAW.CR3`, SHA256
`b3c08a5c7a97299dfd58896a12b939e7b43ec78682761812524825e6e5d087be`.
LibRaw 추출은1620×1080/424040B, 시작은20B CISZ 박스다. 원본의137768에 CISZ,
137788에176B hvcC(version1), 137964에colr, 137983에pixi,137999에IMGD가 있다.
다른 프리뷰 시작40304/70119도 CISZ 다음 hvcC를 담는다. 단순히 컨테이너 이름으로
H.265라고 추정했던 기존 코드와 구분한다. hvcC는
[MP4 등록소의 HEVC configuration](https://mp4ra.org/registered-types/sample-entry-boxes)다.
센서 현상 성공은 기존 코퍼스 검사로 확인하며 프리뷰 HEVC 디코딩은 미구현이다.

새 분류기는 최대32박스/64KiB 시작 범위 안에서 길이를 검증한 hvcC version1을 찾는다.
CISZ/ftyp만 있고 설정 레코드가 없거나 잘린 경우 Unknown으로 분류한다. 새 코덱은
추가하지 않는다. 절단/초과 길이/잘못된 JPEG 보고·실제 JPEG의 우선순위를 검사했다.

## 형식별 현황과 후보

- 현행 LibRaw0.22.2는 그대로 유지한다. 공식 카메라 목록은
  [모든 기능 활성 빌드 조건](https://www.libraw.org/supported-cameras)을 명시하므로
  모델 이름만으로 우리의 압축 형식 지원을 확대하지 않는다.
- Nikon Z8 HE는 기존 실제 코퍼스의 센서 미지원이다. HE* 추가 표본은 오너72 대기다.
  Rawler는 [API 안정성 안내](https://github.com/dnglab/dnglab/blob/main/README.md)와
  [NEF 구현](https://github.com/dnglab/dnglab/blob/main/rawler/src/decoders/nef.rs)을 검토했다.
  열람한 Rawler0.8.0 Cargo 메타데이터의 라이선스는 LGPL-2.1이다. 고정 후보 비교는 아래에 기록한다. 채택하지 않는다.
- 손실 DNG는 JPEG 빌드 의존성과 표본이 남았다. 기존 Apple/DJI DNG 성공을 손실 DNG
  성공으로 바꾸지 않는다. 오너2/72 및 빌드 capability를 함께 확인해야 한다.
- 자동 렌즈는 [Lensfun의 렌즈/캘리브레이션 계약](https://lensfun.github.io/manual/latest/el_lens.html)을
  검토했다. 현재 수동 방사 왜곡/비네팅과 프로파일 다항식/색수차는 같은 모델이 아니다.
  계수를 그대로 대입하는 변환은 채택하지 않는다. 정확한 렌즈/촬영 조건 표본·프로파일 출처/
  버전·변환 오차·재배포 조건을 확보한 뒤 E/F를 구현한다.
- 내장 GPU는 Windows 장치 실측이 없으므로 지원 판정 변경 없음(오너72).

로그: `target/task-timing/roadmap-111-115/raw-113-2.log`, `raw-format.log`.
최초 CLI 호출은 종속 피처만 켜서 앱 백엔드가 없었으며 `--features libraw`로 수정했다.
113 A/B와 C의 제한 후보 비교를 수행했다. C의 모든 품질/취소·Windows 비교와 D~G 전체 완료는 아니다.


## 고정 Rawler 후보와 실제 센서 비교

DngLab/Rawler0.8.0 태그 commit `ae01bcb2d0f8a74f9dfbb9f7b5c7e315c8e668b7`을
격리된 `target/task-timing/roadmap-111-115/dnglab-0.8.0`에 clone했다.
`cargo build --release --locked -p dnglab` 성공99.05초. 제품 Cargo.lock/의존성에는 넣지 않았다.
후보 Cargo.lock SHA256 `d0857430219741ce6a65d475bbab722e8824289332dde8600ffd01d85f11ead9`,
Linux 실행본 SHA256 `58c8fa7cba2ed1e387925393328bbe85ee579f5f075eec36e8bf499df2bc8554`.

현행 LibRaw0.22.2/capabilities0x50과 아래 **같은 원본**을 사용했다. Nikon/Canon/DJI의
원본 SHA256/출처는 `assets/test-raw/manifest.toml`이다. 오너 Sony 원본SHA256은
`c3d94785ba0e63460bb27216efcdc86c9d1c5f8c8e69c26f8681970632ae7bdc`이며 재배포하지 않는다.

| 원본 | LibRaw 센서 경로 | Rawler 센서 경로 | 비교 결과 |
|---|---|---|---|
| Nikon Z8 HE |UnsupportedFormat|HighEfficency not supported|HE 지원 확대 후보로 기각|
| Nikon Z8 무손실14bit |8280×5520 u16 CFA|같은 치수 CFA|45,705,600값 중33,147,835값 다름, 최대1DN·평균절대0.72525DN|
| Canon R5m2 CRAW |8480×5650 u16 CFA|같은 치수 CFA|전체 센서 바이트 MD5 일치|
| Sony α7 IV 오너 축소 RAW |5120×3584/4채널 interleaved|같은 센서 치수/3채널|layout/WB 계약이 달라 해시 직접 일치 비교 불가|
| DJI FC6310 DNG |5472×3648 u16 CFA|같은 치수 CFA|전체 센서 바이트 MD5 일치|

MD5는 후보 도구와 센서 바이트를 대조하는 진단용이며 발행자 신뢰/배포 보안 해시가 아니다.
Canon 일치값 `b5febbd5fba3628aeeb3dfc02f00f7a3`, DJI `640ade8181fc22615fd95a3139041a33`.
Nikon 차이는 실제PGM의 big-endian u16을 변환해 위치별로 검사했다. 어느 쪽이 정답인지는
카메라 정답 없이 판정하지 않는다. 최초 PGM 헤더3행 가정은 실패했고 후보의1행 헤더를
확인한 뒤 수정했다. `--meta --raw-checksum`을 같이 넘기면 metadata만 수행하므로
메타와 실제 센서 checksum은 별도 명령으로 실행했다.

캘리브레이션도 다르다. Canon의 LibRaw/Rawler white는16383/14888이고 active는
(258,162,8222,5488)/(260,164,8214,5478)다. Nikon white도16383/15892로 다르다.
Sony의 LibRaw는 WB 적용 여부와 원래 WB를 별개로 기록하며 white17536인 반면,
Rawler는WB(1,1,1), white15360/3채널이다. 동일 센서 성공만으로 같은 렌더 계약이 아니다.

| 원본 | LibRaw open+unpack ms | LibRaw 프로세스 RSS KiB | Rawler checksum 프로세스 초 | Rawler RSS KiB |
|---|---:|---:|---:|---:|
| Nikon 무손실 |972.336|184204|0.50|224980|
| Canon CRAW |843.773|197396|0.49|344636|
| Sony 오너 |345.618|292352|0.29|198596|
| DJI |88.322|83552|0.10|102356|

LibRaw는 새 `photo-raw/examples/decoder_probe`의release open+unpack 시간이고 RSS에는
센서 복사/LE 출력이 포함된다. Rawler 시간에는 CLI/MD5가 포함되며 병렬 디코딩·캐시 조건도
동일하게 통제하지 않았다. **속도 우위 판정이나 제품 자원 상한으로 사용하지 않는다.**
취소/손상 코퍼스 전부·행렬/방향 전체·Windows·최종 화질 비교는 잔여다.

판정: HE 문제를 해결하지 못하고 기존 보정/좌표 계약도 달라 선택 디스패치를 도입하지 않는다.
HE지원 후보나 동일 결과를 보장하는 변환/참조 자료가 생기면 C/D를 재개한다. LGPL 배포
검토도 필요하며 연구 clone의 성공이 제품 재배포 승인은 아니다.

재현은 고정 후보의 `dnglab analyze --meta --json <RAW>`와 별도의
`dnglab analyze --raw-checksum <RAW>`다. 현행 후보는
`cargo build --release -p photo-raw --features libraw --example decoder_probe`로 빌드한다.
`decoder_probe` stdout은 **바이너리 센서 값**이므로 Windows PowerShell의 텍스트 리디렉션으로
저장하지 않는다. 명령을 실행할 때 `Start-Process -RedirectStandardOutput`을 사용한다.
로그/측정/픽셀 차이: `target/task-timing/roadmap-111-115/{rawler,libraw,nikon}*`.
