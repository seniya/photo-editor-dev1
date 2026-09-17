# XMP 검토 묶음 — Linux 검증

2026-09-17, 로드맵71. [결정](../adr/ADR-0080-XMP-검토-묶음과-ID-직접-조회.md),
[Windows 안내](../guides/xmp-review-batches.md). CI와 대체 러너는 실행하지 않았다.

## 동작과 회귀

선택 ID의 준비된 PK 조회, 안정 ID 커서의1~100장 묶음, 요청 시점 전체/남은 수,
묶음별 baseline/파일32MiB 제한, 명시적 다음/현재 묶음 읽기를 제공한다.
카탈로그 스키마와 저장·적용 전 재대조 계약은 바뀌지 않았다.

- 미선택 손상 payload를 읽지 않는 선택 질의, 중복/없는 ID 거절, 빈 선택.
- 205행/37장 전체 순회의 중복·누락 없음, 마지막/빈 묶음과 잘못된 크기 거절.
- 앞100장 충돌 해소·커서 앞 재충돌·다음 행 삭제 뒤 올바른 후속 범위.
- 묶음 사이 저장 후 최신 revision, 실제 writer/파일 작업자의5장/2장 순회 메타데이터.
- baseline 합산32MiB 초과 거절 후 같은 커서에서1장씩 복귀. DB revision 보존.
- 100행/800×600/배율1·1.5·2의 실제 egui 포인터 다음 버튼, 취소/오류의 기존 선택·커서 보존.
- 기존 저장·충돌·실패 격리·취소·정상 종료·복원과 비모달 편집 보호 회귀.

| Linux 검사 | 결과 | 명령 경과 |
|---|---|---:|
| 기본 workspace, 실제 Vulkan 강제 | 712 통과 | 22.10초 |
| LibRaw workspace, 실제 Vulkan 강제 | 782 통과 | 60.67초 |
| 후속 기본 XMP 관련 | 69 통과 | 8.07초 |
| 후속 LibRaw XMP 관련 | 73 통과 | 12.51초 |
| clippy 기본/LibRaw 모든 타깃 | 모두 통과 | 2.37/9.83초 |
| fmt·diff / core wasm32 | 통과 | wasm1.22초 |
| 실제 RAW13종 일괄 적용 하네스 | 재구축13·정합13, SHA256 동일 | 32.60초 |
| Vulkan 화면 하네스 | 12화면 생성 | 33.45초 |

통합 검사 뒤 사용하지 않는 기존 범위 enum을 제거하고 기본 크기 초기화·예산 안내를 정리했다.
후속은 관련 양쪽 구성과 정적 검사로 검증했으며 전체 검사를 이유 없이 반복하지 않았다.
실제 RAW 하네스는 DB/XMP/원본 보존 검증이며 센서 디코딩 성능 측정이 아니다.

## 질의 측정

`cargo test -p photo-catalog --release selected_query_benchmark -- --ignored --nocapture`
합성5만 정상 DB행, 선택100 ID, 동일 프로세스11회·준비된 DB/따뜻한 캐시의 중앙값이다.
과거 PHOTO_QUERY 전체 역직렬화·HashSet 필터와 새 API를 같은 데이터에 순서대로 실행했다.

| 질의 | 중앙값 |
|---|---:|
| 과거 전체5만 행 읽기 후100 ID 필터 | 108.055ms |
| 새100 ID 직접 조회 | 0.652ms |
| 재구축100장 묶음·baseline/전체/남은 수 | 2.351ms |

콜드 디스크·최대 지연·전후 실제 창 반응·Windows 성능으로 확대하지 않는다.
전체/남은 수 COUNT는 여전히 O(n)일 수 있다. 행 payload와 원문은 현재 묶음만 물질화한다.
장기 고정 모집단이 아니므로 커서 앞 신규 사진/충돌은 새 범위에서 재탐색해야 한다.
전체 RSS 예약·선택/커서 재시작 복원·이전 묶음 선택 보관은 미제공이다.
제품 release 실행본 빌드는 배포 산출물 요청이 없어 생략했고 질의 측정 타깃만 release로 빌드했다.

## 화면

실제 Linux GTX1070/Vulkan 오프스크린 결과이며 Windows 실기 판정이 아니다.
전체12개는 `target/task-timing/roadmap71/screens/`에 보관하고 대표2개를 문서에 남겼다.

![재구축 묶음 800×600](../images/xmp-review-batches/xmp-rebuild-result-800x600-1.png)
![정합 묶음 800×600 배율2](../images/xmp-review-batches/xmp-reconcile-result-800x600-2.png)

원시 명령 로그는 `target/task-timing/roadmap71/`, 시간/실패 기록은 후속 state를 따른다.
