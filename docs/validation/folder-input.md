# 폴더 입력 준비 분리 — Linux 검증

2026-09-12, [로드맵46](../roadmaps/roadmap_46.md). **A~J 개발·Linux 검증 완료**.
제품 계약은 [ADR74](../adr/ADR-0074-폴더-입력-준비와-단일-writer-등록.md),
Windows 실기는 [별도 안내](../guides/folder-input.md)를 따른다.

## 측정 범위

폴더 순회·RAW 헤더/XMP 준비는 DB 없는 작업자에서 수행한다. 결과 채널32·등록 대기32·
활성 준비1이 상한이다. RAW 디코더 내부 메모리와 전체 RSS 상한은 아니다.
등록은 기존 단일 writer의 FULL chunk 트랜잭션이며 ID·기존 편집/XMP 계약을 유지한다.
원본 준비 전후와 chunk 직전 크기/수정 시각을 재검사한다. 같은 크기·수정 시각 보존 교체,
검사 직후 외부 변경의 원자적 차단이나 전체 내용 해시 검증을 의미하지 않는다.

## 검증 항목

- 제한 생산/역압, 가득 찬 채널 drop 회수, 활성 읽기 취소·반환 후 완료.
- 준비 뒤 교체/삭제, chunk 대기 중 교체와 정상 입력 등록/체크포인트 보존.
- 개별 파일 오류 뒤 정상 입력·명시적 종료, 기존 시작 전 취소 회귀.
- 실제13종 헤더/XMP 기준선,40입력(39정상 복사본+손상1),32등록 뒤 취소·재개,
  목록 명령과 기존 ID/저장 명세 유지.
- 5만 실제 작은 파일·채널32·FULL chunk32·카탈로그 재시작. 합성 입력 함수로
  RAW 메타데이터만 대체하며 실제5만 RAW 디코딩 성공으로 주장하지 않는다.

진행 로그: `target/task-timing/roadmap46/`. 통과 뒤 변경이나 새 실패 근거 없이 전체
검사를 반복하지 않는다. Linux/Windows CI와 대체 러너는 실행하지 않는다.

## 결과

Linux x86_64, LibRaw0.22.2, GTX1070/Vulkan Hardware, NVIDIA535.309.01.

| 검사 | 결과 | 명령/하네스 경과 |
|---|---|---|
| 전체 기본 구성 | 638개 통과 | 17.15s |
| 전체 LibRaw·실제 Vulkan | 708개 통과 | 54.26s |
| 메시지 Box 조정 후 기본 library | 47개 통과 | 5.14s |
| 후속 입력·panic / UI 집계 | 기본6개 / 1개 통과 | 3.84s / 0.20s |
| 후속 LibRaw library | 52개 통과, 실제 RAW/GPU 포함 | 38.45s |
| 마지막 파일명 오류 보강 | 기본 관련1개 통과 | 3.75s |
| 최종 clippy | 기본·LibRaw 두 구성 통과 | 로그에 각 경과 보존 |
| fmt / core wasm32 | 통과 | wasm0.12s |
| 실제 RAW 취소·재개·혼합 | 13종40입력,39정상 등록·손상1 실패,시도2·최종 명세/revision 보존 | release2.16s |
| 5만 파일 등록·재시작 | 5만 등록/실패0,writer high-water32,채널32·활성1 | debug43.90s |

전체 검사 후 메시지 할당 방식·실패 문구·하네스만 바뀌어 관련 구성과 정적 검사를 재검증했다.
전체 검사를 다시 실행했다고 합산하지 않는다. 5만 파일의 최대 RSS는36044KiB이며
검사 중 다른 workspace 검증이 겹쳤다. 이 시간은 독립 성능 비교 기준선이 아니다.
최종 실제 RAW 혼합 최대 RSS는550680KiB다. GPU 계산/출력 형식은 변경하지 않았으므로
기존60MP 픽셀/전체 출력 코퍼스·동일 화면 캡처를 반복하지 않았다. 전체 GPU 회귀와 새 혼합
실제 출력·UI 집계 검사를 사용했다.

실파일13종은 manifest의 **헤더/XMP 입력** 범위다. Nikon HE도 헤더 등록 대상이지만
센서 디코딩 지원 판정을 바꾸지 않는다. 세 복사본씩39개와 손상RAW1개,손상XMP를 섞었다.
32개 등록 뒤 취소하고 저장 후 재개했으며,재개 중 추가 저장·원본 열기·썸네일·640px 출력을
모두 확인했다. 가져오기 완료 전 실제 출력 Running을 관측했다.

단일 실행에서 순차13종 헤더/XMP 준비는5.803ms,가져오기 중 저장 응답1회는3.578ms,
세대가 일치한 페이지44회 응답 최대는10.910ms다. 순차 준비 시간은 이전 UI 대기 시간이
아니며 두 수치를 전후 가속 비율로 비교하지 않는다. OS/창 표시/Windows 지연도 아니다.
입력 채널은 writer를 기다릴 수 있지만 writer는 채널 수신을 기다리지 않는다.

## 재현

```sh
cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
cargo test --release -p studio --features libraw --no-run
# 위 빌드가 출력한 테스트 실행 파일을 사용한다.
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan target/release/deps/studio-e02f756b79fb5664 import_corpus_commands_cancel_resume_probe --ignored --nocapture
# 5만 파일은 메타데이터 합성 주입. 실제 RAW 디코딩 검사가 아니다.
cargo test -p studio import_fifty_thousand_files_probe -- --ignored --nocapture
```

최초/최종 release 테스트 빌드는78.80/78.65s다. 중간 정적·하네스 실패와 재검사 이유는
[연구 기록](../research/research-agenda.md#폴더-입력-준비-분리-후속-2026-09-12-로드맵46)에 남겼다.
최종 실파일 측정 뒤 변경은 사라진 파일 오류의 파일명 보강이며 정상 입력·측정 경로는 같다.
Windows/Dx12·NTFS와 실제 오너 입력 반응은 [오너51](../OWNER-ACTIONS.md#51-로드맵46-windows-폴더-입력-준비등록재개) 대기다.

최종 제품 release 앱은 `studio 0.0.0 (5f6f0fec84a5; linux-x86_64; libraw=true)`이며 빌드40.58s와 `--version` 응답을 확인했다.
최종 인계·시간은 [state](../state/20260912_225800.md)에 기록했다.
