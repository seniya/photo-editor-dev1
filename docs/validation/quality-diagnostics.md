# 밝기 구간 진단 — 로드맵108

2026-09-20 Linux: `cargo test -p photo-core camera_look` 4개,
`cargo test -p studio camera_analysis` 3개 통과. 명령 시간 0.85s / 11.76s (빌드 포함).

중립/후보/참조 RGB8의 같은 ROI에서 학습에 쓰지 않은 8×8 체크무늬 블록을 비교한다.
참조 최대 채널 0..63/64..127/128..191/192..255별 표본 수·RGB MAE·하나 이상
255인 픽셀 수를 전/후/참조 각각 표시한다. 빈 구간은 n=0이다. 채택 허용 오차는 미설정이다.
곡선을 RGB8로 반올림한 진단과 기존 float 전체 MAE는 양자화 때문에 미세하게 다를 수 있다.

Windows: 후속 브랜치에서 `cargo run -p studio --features libraw --release` 실행 후
카메라 색감 비교 → 밝기 구간별 진단 → 진단 복사. Sony 밝은 실패/정상 개선/중간 밝기
각각의 원본·JPEG·적용 전후 PNG·전체 편집/commit을 오너72에 연결한다.
현재 진단은 축소 학습 표본이다. 최종 출력 품질·순위 보존·공식 차트 E2c 통과를 뜻하지 않는다.
