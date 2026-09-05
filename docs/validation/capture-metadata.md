# 촬영정보 추출·검색 검증

> 2026-09-05 · Linux 개발 검증 · [ADR-0017](../adr/ADR-0017-촬영정보와-카탈로그-v2-이행.md)

`crates/raw/tests/capture.rs`가 매니페스트의 로컬 RAW 13개를 읽었다. 서로 다른 자식 프로세스에
`TZ=UTC0`, `KST-9`, `EST5`를 주어 전체 촬영정보 출력이 같은지 비교했다. 원본에는 쓰지 않았다.
로컬 코퍼스가 없는 CI에서는 부재를 명시하고 해당 파일을 건너뛴다.

| 필드 | 확보 | 관측 |
|---|---|---|
| ISO | 13/13 | 모든 파일에서 양수 |
| 셔터·조리개·초점거리 | 각각 12/13 | Hasselblad CFV-50c 미보고 |
| EXIF 촬영 현지 시각 | 12/13 | Sigma SD1 Merrill X3F는 해당 태그 미보고 |
| EXIF 오프셋 | 9/13 | Canon 5D IV·DJI·Sigma·Hasselblad 미보고 |
| 렌즈 문자열 | 10/13 | DJI·Sigma·Hasselblad 미보고 |
| 판독 오류 | 0/13 | 미보고와 오류를 구별 |
| 프로세스 TZ 독립성 | 13/13 × 3 | 원문/오프셋/검색 값 동일 |

예: Sony A1은 `2021:04:05 15:29:40`, 명시적 `+00:00`을 보고한다. Canon R5 II는
`2024:08:20 12:16:04`, `+02:00`이다. Canon 5D IV는 시각만 보고하며 UTC로 간주하지 않는다.
Hasselblad의 `2000:05:03 15:45:27`처럼 카메라가 기록한 날짜의 실제 정확성까지 보증하지 않는다.
Nikon Z8 HE도 촬영정보는 읽으며 센서 디코딩 불가라는 기존 제한은 유지한다.

순수 모델 테스트는 윤년·잘못된 날짜·오프셋·빈칸 미상·중복 오류·비유한 숫자를 검증한다.
카탈로그 테스트는 재시작 복원, 날짜/ISO/렌즈 결합 검색, 누락 제외, 잘못된 범위 거부,
v1→v2의 ID/편집/선별/XMP 보존과 사전 백업, 중간 DDL 실패 롤백을 검증한다.
C ABI 크기는 Rust 예상치만 비교하지 않고 실제 C++ `sizeof`와 대조한다.

```bash
cargo test -p photo-raw --features libraw --test capture -- --nocapture
cargo test -p photo-core -p photo-catalog
```

Windows 실제 UI의 표시·입력·검색 결과는 [오너 절차](../guides/run-studio.md#8-03-c-촬영정보와-기존-db-이행)를
따라 별도로 판정한다. 현재 오너 결과는 미실행이다. TZ 비교는 PC 시간대 설정을 변경하지 않는다.
