# Roadmap 121 — 남은 일 통합 계획 (문서 정리 이후 진입점)

> 작성: 2026-09-24 · 갱신: 2026-09-27 · 상태: B 트랙 종료 — B1(Windows 확인 대기)·B2(시제품)·B3(예방)·B4 완료, B5·B6 측정 후 보류. 남은 A·C는 오너 입력 대기 · 브랜치: 통합 `dev` (기존 후속 기능 포함)
> 기준: [STATUS](../STATUS.md) · [v1 범위](../product/v1-scope.md) · [출시 조건](../product/v1-release-criteria.md) ·
> [오너 조치](../OWNER-ACTIONS.md) · [연구 과제](../research/research-agenda.md)

## 배경

2026-09-24 문서 정리로 로드맵 01~120을 저장소 작업 트리에서 내렸다(`git show dd864b4:docs/roadmaps/roadmap_NN.md`로 열람).
그 안에 흩어져 있던 **아직 끝나지 않은 일**을 이 문서 하나로 모은다. 완료된 단계의 설명은 옮기지 않는다.
라이브러리 소스 로드맵122도 개발·Linux 검증을 마쳤다([저장 계약](../design/catalog-storage.md#라이브러리-소스--db-v9-roadmap_122-l1)).
UI 피드백 roadmap_123의 개발·Linux 검증도 완료했다. Windows UI 확인은 [roadmap_124](roadmap_124.md),
남은 출시·자료 대기는 이 문서의 A·C를 유지한다. 다음 개발 계획 번호는 125다.

트랙별 현재 상태는 아래와 같다. A·C는 필요한 입력이 확보된 항목부터 진행한다.

| 트랙 | 내용 | 누가 막고 있나 |
|---|---|---|
| A. v1 출시 판정 | W1~W6 Windows 통합 검사, 배포/정책, 최종 Go/No-Go | 오너(Windows 실기·결정) |
| B. 개발 완료·측정 후 보류 | B1~B4 개발 완료, B5·B6 연구 과제로 이관 | 새 착수 항목 없음 |
| C. 자료·결정이 있어야 가능한 개발 | 품질·지원 확대·AI·배포 자동화·구조 전환 | 표본·기준값·정책 |

## A. v1 출시 판정 (현재 No-Go)

v1 기능은 로드맵100 구현에 고정했다([ADR-0095](../adr/ADR-0095-v1-범위-고정과-출시-조건-중심-로드맵.md)).
개발 측 보존 검증·측정 준비·DXC 동봉·판정 도구는 끝났고 [최종 대조](../validation/v1-release-review.md)는
**No-Go / 외부 근거 대기**다. 기존 29개 판정은 통과0·부분4·대기20·차단5.

| 순서 | 할 일 | 완료 기준 | 근거 |
|---|---|---|---|
| A1 | 후보 커밋·Windows 실행본 SHA-256 고정 | `release-results.json`의 candidate 채움 | [release-owner-results](../guides/release-owner-results.md) |
| A2 | W1~W4 기본 작업·저장/복구·정밀/출력·입력 | 오너 결과 접수, P0/P1 재현 시 최소 수정 | [v1-owner-validation](../guides/v1-owner-validation.md) |
| A3 | W5 성능/자원(C1 D3D12 수치)·색(E2c) | 수치 기록, E2c는 공식 기준값 확보 후 | [OWNER-ACTIONS](../OWNER-ACTIONS.md) |
| A4 | W6 패키지(PACKAGE-DXC P1)·설치/복귀·고지/소스·정책 | 새 폴더 설치에서 DynamicDxc 로드·업데이트/복귀 | [v1-distribution-policy](../product/v1-distribution-policy.md) |
| A5 | 재판정 | `scripts/release-readiness.py` 차단 0 + 오너 결정 | [ADR-0097](../adr/ADR-0097-v1-통합-시나리오와-후보별-출시-근거.md) |

개발 측 작업: 오너 결과가 들어오면 결함을 재현·수정하고 모든 개발된 기능과 함께 `dev`에 검증·병합·푸시한다.
오너에게 Windows 확인 방법과 DB 호환 경계를 안내한다. 통합 `dev`를 후보로 지정하면 W1~W6에 더해
[추가 기능 시나리오](../guides/followup-owner-validation.md)를 확인한다. 병합 전 후보의 판정을 자동 승계하지 않는다.
브랜치 분리 규칙은 [ADR-0128](../adr/ADR-0128-개발-기능의-dev-통합.md)로 대체했다.

## B. 종료한 개발 트랙

B1 소스 컴파일 경로의 vendor libjpeg, B2 격자 차분 코덱 시제품, B3 GPU 자원 해제 순서,
B4 WB 분리·작업면 재사용은 개발·Linux 검증을 마쳤다. 구현 범위와 수치는
[STATUS](../STATUS.md), 결정·대안은 [ADR-0120~0123](../adr/README.md)에 보존한다.
Windows 손실 DNG 실행은 오너 G, 격자 차분의 DB 적용은 C에 남았다.
B5·B6 새 영역 계산·할당 최적화는 측정 후 보류했고 [연구 과제 §3.5](../research/research-agenda.md#35-노이즈-감소선명화-비용과-인터랙티브-16ms)에 근거·재개 조건을 모았다.

## C. 자료·결정이 있어야 가능한 개발

| 영역 | 남은 개발 | 재개 조건(필요한 입력) |
|---|---|---|
| Sony 밝은 사진 과다(SONY-BRIGHT) | 원인 조사·곡선 보호/거부 기준 | 실패 RAW·JPEG·보정값 — [연구](../research/research-agenda.md#sony-bright) |
| E2c 유채색 정확도 | 측정·미달 시 단계별 원인 분리 | SpyderCHECKR 공식 기준값(오너 #9) |
| 새 작업 색공간 | 실사진 품질 비교 후 채택/기각 | E2c 기준값·독립 사진 |
| 전체 자원 회계 | Windows RSS·드라이버 메모리 관측, 부분 디코딩 | Windows 실측, 경로별 할당 수명 |
| 지원 확대 | 자동 렌즈 보정, Nikon HE, Canon CR3 HEVC 프리뷰, 대체 디코더, 내장 GPU | 광학 정답·표본·장치, Nikon HE 방침(오너 #7) |
| 로컬 AI 마스크·보정 제안 | 모델 선택·추론·제안 UI·래스터 저장 연결 | 정답/수정 시간 평가 자료, 모델 재배포 조건 |
| 배포 자동화 | Windows 설치/제거 판정, 서명 검증기의 DB v7 한정 해소, 자동 업데이트 UI, 앱+DB 복귀, 서명 키 교체/폐기 | W6·제품/배포 정책(오너 #70) |
| 구조 전환 | 범용 DAG 엔진·Tauri 시제품 | 현 구조로 풀리지 않는 재현 병목([ADR-0108](../adr/ADR-0108-의존성-캐시-유지와-구조-전환-조건.md)) |
| 격자 이력 차분 저장의 DB 적용 | 차기 스키마의 `parent` 열·정리 rebase·상한 8/16·전체 행 deflate 선택([ADR-0121](../adr/ADR-0121-래스터-격자-이력의-차분-저장-시제품.md)) | 실제 칠하기 사용 자료(획 분포·단계 수) |
| 작업자 디바이스 공유 | 작업자별 GPU 디바이스를 하나로 | 보류 유지 — 이득 근거 없음 |

하지 않기로 한 것: 마스크 자동 추적, AI 경계의 16선분 강제 근사, 검증 없는 렌즈 계수 전사,
DB 호환을 무시한 구버전 자동 실행.

## 공통 규칙

- 새 저장 형식은 구버전 읽기·왕복·손상·중단/재시작을 검사한다. 현재 `dev`는 DB v9, 래스터 격자 편집은 PED9다.
- GPU/RAW/동시성 변경은 기본·LibRaw 두 구성과 실제 Vulkan으로 검증하고 Windows Dx12 확인은 오너 항목으로 남긴다.
- 주요 결정은 ADR, 실패·보류는 research-agenda, 현재 사실은 STATUS, 오너 조치는 OWNER-ACTIONS에 남긴다.
