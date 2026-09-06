# 로드맵 06 개발 검증과 출시 판정

2026-09-06 · Linux x86_64 / NVIDIA GTX 1070 / 드라이버 535.309.01 / Vulkan.
빌드·코퍼스 캐시는 기존 상태를 사용했다. 개발 산출물은 완료하며 Windows 실제
패키지/실기·외부 정책 판정은 별도다. [오너 절차](../guides/release-candidate.md),
[판정표](release-results.json), [작업 시간](../state/20260906_140812.md).

## 산출물과 범위

| 단계 | 확인한 산출물 | 남은 판정 |
|---|---|---|
| 06-A | 근거 파일·실행 환경·항목 누락 검사, 결함 P0~P3 분류 | F/O/C1 개별 Windows 수치/근거 |
| 06-B | 외부 157개 Windows 계획 의존성의 원문·원본 archive, 16개 고지 보충, Rust 런타임·폰트 고지. 실제 빌드 기록/실행본/소스 대조 도구 | Windows 빌드의 실제 수집·네이티브 링크 및 MSVC 런타임·법률 검토 |
| 06-C | 검증된 새 커밋 폴더 설치, 변조/중복/경로 거부, 이전 실행본·DB 보존. 이행 전 백업으로 복귀하는 계약 | Windows 설치/파일 잠금·새 버전/복귀 실기 |
| 06-D | 선형 sRGB 면적 평균 축소, 투명 경계·취소·PNG/JPEG 출력 | 사진 표본의 Windows 육안 판정 |
| 06-E | 출시 후보/지원 경계 안내, 통합 검사, 미판정 항목과 다음 계획 | 제품명·XMP URI·지원/출시 정책과 외부 출시 결정 |

고지 계획 목록은 실제 Windows 실행본에 대한 완료 판정이 아니다. 원본 archive 총량은
37,273,111바이트다. [수집 근거](../legal/notice-inventory.md),
[ADR-0030](../adr/ADR-0030-출시-근거와-검증된-버전-폴더.md).

패키징 검토 중 LibRaw 환경 변수가 원래 없으면 변경 감시도 등록되지 않는 캐시 결함을
찾았다. 두 경로의 감시를 항상 등록하도록 수정했다. 실제 Cargo에서 기본 빌드→존재하지
않는 설치/소스 경로 설정→다른 소스 경로→환경 해제를 실행했다. 중간 두 실행은 지정한
소스가 없다는 오류를 반환하고 해제 후 성공했다. 잘못된 경로에 이전 캐시가 재사용되지
않음을 확인한 검사다. Windows 컴파일러·링크 검사는 수행하지 않았다.

## Linux 검사

검사 코드: `b16ed8c` 위의 06-D/E 작업 트리이며 최종 기능 커밋은 `cc0088a`다.
CI는 실행하지 않았다. GPU 검사에는 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`을
적용해 어댑터가 없으면 실패하도록 했다.

| 검사 | 결과 | 명령 벽시계 |
|---|---|---|
| 전체 workspace LibRaw | 396개 통과, studio 68개·명시 성능 2개 제외 | 41.396초 |
| 전체 workspace 기본 | 341개 통과 | 6.294초 |
| Python 고지/설치/출시 근거 | 16개 통과, ASCII 로캘도 통과 | 최종 0.35초 |
| PowerShell 7 Linux | 문법·정상/한글 경로·누락·MZ·원본 SHA 검사 통과 | 0.51초 |
| 실제 Cargo 환경 전환 | 예상 실패 2회·기본 빌드/복원 성공 | 0.90초 |
| release 실제 RAW 8회 | 저장/출력/재시작·원본/DB/XMP 보존 통과 | 관측 포함 5.152초 |

clippy LibRaw/기본은 0.644/0.739초, fmt 0.300초, core wasm32 0.127초,
release 실행본 20.650초로 모두 통과했다. 버전 식별도 확인했다. 첫 새 PNG 검사 컴파일은 `BufRead` 입력 누락으로 실패했고 BufReader로 고쳤다.
clippy는 테스트의 고정 크기 `chunks_exact`를 배열 슬라이스 순회로 바꾸도록 지적했다.
관련 검사만 재실행하며 이미 통과한 전체 테스트는 반복하지 않았다.

## 축소 화질과 비용

[ADR-0031](../adr/ADR-0031-출력-축소의-선형-면적-평균.md).
64×64 한 픽셀 흑백 체크무늬의 8×8 출력은 기존 최근접에서 모두 0이었다. 새 필터로
PNG를 저장하고 재디코딩한 모든 RGB는 **188**(선형 광량 50%)이다. 3→2 경계의
광량 2/3는 213으로 보존된다. alpha 0인 빨강과 불투명 파랑의 평균은 파랑/alpha128이며
숨은 빨강이 번지지 않는다. 무축소 바이트·치수 반올림·취소·기존 파일 보존도 검사했다.

실제 `DJI_FC6310.DNG`를 같은 release 검사로 각각 8회 노출/WB 변경→JPEG 긴 변320→
Worker 종료→DB/XMP 재열기했다. 기존 05 실행본과 변경 실행본을 별도 프로세스로 측정했다.

| 지표 | 기존 최근접 (14:29 KST) | 면적 평균 (14:32 KST) |
|---|---|---|
| 하네스 / GPU 관측 포함 총시간 | 4.62 / 4.700초 | 5.08 / 5.152초 |
| 회당 중앙값 | 530.1ms | 578.1ms |
| 8개 nearest-rank p95 (=최대) | 703.650ms | 861.858ms |
| 전체 최대 RSS | 508.31MiB | 508.35MiB |
| 2→8회 종료 RSS 증가 | 5.12MiB | 5.13MiB |
| GPU 관측 최대 / 유효 표본 | 139MiB / 24 | 139MiB / 27 |

관측 포함 총시간은 약 9.6% 증가했고 최대 RSS 차이는 약 0.04MiB다. median 계산은
8개 회당 시간의 가운데 두 값 평균이다. 한 번의 전후 집합이므로 잡음·초기화 비용이
포함되며 필터만의 순수 비용이나 통계적 p95 보장이 아니다. GPU는 100ms 휴식과
nvidia-smi 명령 간격으로 읽은 하한, RSS는 자식 rusage의 최대다.
원본 크기 float 중간 버퍼는 만들지 않았다. 큰 RAW의 기존 768MiB 거부 제한을 푼 검사가
아니며 8회 표본을 장시간 누수 부재·5만 장 전체 UI·Windows 자원 판정으로 확대하지 않는다.

## 재현

Linux 개발 명령이며 Windows 명령은 위 오너 절차를 따른다.

```bash
python3 -m unittest discover -s scripts/tests -p 'test_*.py'
python3 scripts/tests/libraw-build-env.py
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --locked --workspace --features studio/libraw,photo-raw/libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --locked --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw -- --exact export_tests::repeated_edit_export_restart_probe --ignored --nocapture
python3 scripts/release-readiness.py --validate-only
python3 scripts/release-readiness.py
```

마지막 명령은 현재 필수 29항목이 미판정/부분/차단이므로 종료 코드 2가 정상이다.
이는 현재 기록의 출시 미준비를 표시하며 Windows 실패 29건을 뜻하지 않는다.
Sony 밝은 촬영 원본 문제는 미해결로 유지한다. 일반 사진 개선 보고와 혼동하지 않는다.
