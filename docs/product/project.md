# 프로젝트 마스터 개요 — 사진 이미지 편집기 (라이트룸형)

> 작성일: 2026-09-02 · 갱신: 2026-09-19 · 버전: v37 · 상태: **로드맵100 개발·Linux 검증 완료 / Windows 오너 실기 대기**
> 본 문서는 기존 5개 문서(00~04)와 이후 진행한 라이선스·RAW 디코더 조사 내용을 종합한 **최상위 개요**입니다. 세부 사항은 각 하위 문서에서 별도로 다룹니다.
>
> 📌 **오너가 직접 처리해야 할 작업은 [docs/OWNER-ACTIONS.md](../OWNER-ACTIONS.md)에 모아 두었습니다.**

---

## 1. 프로젝트 정의

### 한 줄 정의
> **로컬 우선(local-first) · GPU 가속 · 합리적 가격의 RAW 현상 + 사진 라이브러리 관리 애플리케이션**

### 문제 정의 (제품 가설 — 외부 사용자 검증 예정)
1. Lightroom은 사실상 표준이지만 **구독 강제 + 반복적 가격 인상**으로 이탈 수요가 존재한다.
2. 무료 오픈소스 대안(darktable, RawTherapee)은 기능은 강력하나 **학습곡선과 라이브러리 UX**가 진입장벽이다.
3. Lightroom Classic조차 **대형 카탈로그에서 느려진다**는 불만이 반복된다.
4. 사용자는 사진을 **클라우드에 강제 업로드하지 않고** 쓰고 싶어 한다.

### 비목표 (Non-Goals)
- Photoshop급 픽셀 합성/레이어 편집
- 영상 편집
- 클라우드 스토리지 사업 (v1 기준)
- 소셜 네트워크 기능

---

## 2. 포지셔닝 & 타겟

> "전문가에게는 darktable급 제어와 Capture One급 응답성을, 취미 사용자에게는 Luminar급 쉬운 시작을 제공하되, 사진과 편집 데이터는 사용자 디스크에 표준 형식으로 남긴다."

- **1차 타겟**: Lightroom 구독이 부담스럽지만 오픈소스 대안의 UX는 감당하기 어려운 세미프로/프로 사진가
- **2차 타겟**: 무료 도구를 쓰다 darktable류에서 좌절한 취미 사진가
- **3차 타겟(v2+)**: 테더링·색 일관성이 필요한 스튜디오/커머셜 사진가

### 차별화 지점 (우선순위)
1. 가격 정책 (영구 라이선스 지향)
2. 속도 (GPU 우선, 대형 카탈로그에서도 빠른 응답)
3. 낮은 학습곡선 + 깊은 제어의 공존 (기본/전문 모드 이원화)
4. 로컬 우선 · 프라이버시
5. 개방형 데이터 (XMP 사이드카, 락인 없음)

---

## 3. 제품 목표 (성공 기준)

### 주요 목표

> **합리적인 비용으로, 처음 쓰는 사람은 쉽게 시작하고 전문가는 초기 현상부터 모든 보정을 정밀하게 제어하며 같은 결과를 재현할 수 있는 사진편집기.**

편리함은 전문 지식과 반복 조작의 부담을 줄이는 것이다. 이를 위해 밝기·채도·대비를
과장하거나 보정 과정을 감추지 않는다. 간편·자동 보정의 적용 값과 곡선 등은 확인·수정·해제할
수 있어야 하며, 전문가가 같은 원본의 초기 현상 설정부터 정밀하게 조작해 동일한 결과를
재현할 수 있어야 한다. 간편 조작과 정밀 조작은 같은 현상·편집 체계를 사용하며,
화면을 전환해도 편집 상태와 결과가 유지되어야 한다.

이는 2026-09-06 오너가 확정한 제품 목표이며, 모든 정밀 제어와 재현 검증이 현재 구현·완료됐다는
뜻은 아니다. 동일 결과의 재현은 우리 앱 안에서의 간편·정밀 조작을 뜻하며, 다른 현상기와의
완전한 렌더 호환을 약속하지 않는다. 구체적인 가격과 영구 라이선스 정책은 별도 미결정이다.

### 성공 기준

| 목표 | 성공 기준 |
|---|---|
| 합리적인 비용 | 구매 비용·구매한 버전의 사용 권리·업데이트 범위를 명확히 안내하는 정책 수립. 구체적인 가격·판매 방식은 별도 결정 |
| 간편함과 정밀 제어·재현성 | 간편·자동 보정의 적용 내용을 확인·수정·해제할 수 있음. 동일 원본·현상 엔진 버전·출력 조건에서 초기 설정부터 수동 정밀 조작으로 같은 결과를 재현하고, 간편·정밀 화면 전환 및 저장·복원 후에도 편집 상태와 결과를 유지하는지 검증 |
| 현상 품질 | 제조사 기준값 대비 유채색 평균 CIE76 ΔE*ab < 3을 목표로 검증. 중성·계조·장면별 화질은 별도 판정 ([색 기준](../validation/color-accuracy.md)) |
| 반응성 | Windows에서 입력→프리뷰 응답성을 검증. 엔진 p95 < 16ms와 전체 UI 프레임/입력 지연을 별도 계측 |
| 최초 열기 | 60MP RAW 열기 < 1.5s 목표. 현재 근거는 50~51MP 코퍼스의 CLI 경로이며 60MP 실파일·Windows 화면 표시는 별도 검증 |
| 대형 라이브러리 | Phase 2: 1만 장 질의 p95 < 100ms, UI 프레임 p95 < 16ms. 베타 확장: 5만 장 질의 p95 < 200ms·스크롤 60fps |
| 낮은 진입장벽 | 신규 사용자가 임포트→보정→내보내기를 10분 내 튜토리얼 없이 완주 |
| 사용하기 편리한 workflow | 가져오기→선별→보정→일괄 출력→작업 재개가 자연스럽게 이어짐. 불필요한 화면 이동·반복 입력을 줄이고 현재 작업 상태와 다음 행동을 쉽게 파악할 수 있는지 Windows 실제 작업 시나리오로 검증 |
| 데이터 주권 | 원본 보존, DB 저장·복구, XMP 병기·재구축. 타 도구와의 보정 의미/렌더 일치는 [지원 범위](../design/xmp-compatibility.md)로 제한 |

v1 완료 시나리오: **Windows에서 한 촬영분을 가져와 선별·보정하고 선택한 여러 장을
내보낸다. 종료하거나 원본 디스크가 잠시 빠져도 저장된 작업을 이어간다.**
10분 첫 사용 목표는 지정된 소량 사진과 작업 시나리오로 검증하며, 1만 장 전체 처리 시간과 구분한다.
**사용하기 편리한 workflow**는 첫 사용뿐 아니라 여러 사진을 반복해서 처리하고 저장된
작업을 이어가는 과정까지 포함한다. 앞으로 기능과 UI를 설계할 때 개별 기능의 편의성과
전체 작업 흐름의 연결성을 함께 평가한다.

---

## 4. 기술 방향 (권고안 — 재검토 가능)

### 4.1 전체 스택
```
UI/창     egui + winit (현재 및 Phase 2, ADR-0011·0012)
코어      Rust photo-core (로컬 wasm32 빌드 검증)
RAW       LibRaw 0.22.2 + 좁은 C ABI 심
GPU       wgpu 27 + WGSL (Linux/Vulkan 개발, Windows/D3D12 오너 검증)
카탈로그  로컬 SQLite (WAL) — 소량 studio 통합 구현
편집 저장 DB 정본 + XMP 보존 동기화 구현
```
현재 studio는 SQLite에 편집을 저장하고 기존 XMP를 최초 등록 시 가져온다. Tauri는 도입 일정이 확정된 것이
아니며, egui로 충족할 수 없는 구체적인 사용성 요구가 생길 때 재검토한다.
macOS는 구현 가능성과 별개로 실기 검증·출시 지원을 약속하지 않는다.

### 4.2 이미지 처리 파이프라인 (darktable 벤치마킹)
목표로 삼는 4대 핵심 기법 (전부 구현되었다는 뜻은 아니다):
1. 다중 해상도 파이프라인 분리 (Full / Preview / Thumbnail / Export)
2. 모듈 단위 중간결과 캐싱
3. ROI(화면 가시영역만 처리)
4. 타일링(GPU 메모리 한계 회피)

장기 목표 처리 순서(scene-referred, 32bit float, DAG 지향):
```
RAW 디코딩 → 블랙/화이트 레벨 → WB → 데모자이킹 → 색공간 변환
→ 렌즈 보정 → 노이즈 제거 → 노출/톤 → 컬러 조정(HSL/그레이딩)
→ 로컬 조정(마스크) → 디테일(샤프닝) → 지오메트리 → 출력 색공간
```

현재는 WGSL 현상과 타일링·표시/내보내기 해상도 분리가 구현되어 있다.
수동 렌즈·노이즈·선명화는 공통 현상에 연결했고 32에서 단계별 캐시·가시 타일/팬을
구현했다. 34는 비동기 미리보기, 35는 동일 명세 재계산 생략을 제공한다. 로컬 보정과
DAG 실행기는 향후 과제다. 실제 처리 순서는 각 ADR의 계약을 따른다.

### 4.3 논파괴 편집 모델
- 픽셀을 바꾸지 않고 "편집 명세(edit spec)"만 저장
- 원본 파일은 **읽기 전용**으로만 접근
- Phase 2 저장: 로컬 SQLite에 편집·선별을 먼저 영속 저장하고 XMP 동기화 상태를 관리한다.
- 외부 XMP의 알 수 없는 속성을 보존하며, 충돌·읽기 전용 경로·오프라인·중단 복구 계약을 03-A에서 정한다.
- 현재 03-B는 studio의 DB 정본 이행과 소량 그리드를 구현했다. XMP 동기화·선별/기본 검색·편집 썸네일을 03-C에서 연결했으며 촬영정보 추출·검색과 DB v2 이행도 구현했다 (ADR-0012·0015·0016·0017).

---

## 5. RAW 디코더 전략 — LibRaw 채택

초기 rawler 우선안에서 LibRaw 우선으로 변경했다. 아래 대안 비교는 당시 조사 기록이며
외부 프로젝트의 현재 상태·라이선스는 도입을 다시 검토할 때 확인한다.

| 후보 | 라이선스 | 판단 |
|---|---|---|
| **LibRaw** | LGPL-2.1 또는 CDDL-1.0 (선택 가능) | **채택 · 라이선스 검토 기록 ADR-0003.** CDDL-1.0은 파일 단위 카피레프트로 정적 링크 + 독점 배포 가능. 카메라 커버리지·썸네일·메타데이터 API 최상 |
| rawler | LGPL-2.1 only | 2순위. Rust 네이티브 개발 경험은 최고지만 alpha/API unstable 공식 경고 존재 |
| RawSpeed (C++) | LGPL 계열 | 보조 후보. 순수 decode 속도는 매력적이나 CR3 미지원, 썸네일/메타데이터 없음 |
| rawspeed.rs (신규) | MIT/Apache-2.0 | 장기 관찰 대상. 아직 production 단계 아님 |

**설계 원칙**: `RawDecoder` trait로 추상화하여 디코더를 언제든 교체 가능하게 구성.

**LibRaw 활용 경계** (역할을 명확히 제한):
- `open_file()` → 카메라·CFA·프리뷰 목록. 촬영일·ISO·렌즈 등 EXIF 모델은 03-C에서 확장했다
- `unpack_thumb()` → 사용 가능한 임베디드 JPEG 우선. 불가한 파일은 예산이 제한된 센서 현상 폴백을 사용
- `unpack()` → 순수 센서 RAW + 캘리브레이션 정보(black/white level, WB 계수, color matrix)
- **`dcraw_process()`는 사용하지 않는다** — 데모자이킹·톤매핑은 전량 자체 GPU 파이프라인에서 수행

```
RAW 파일 → LibRaw(추출기 역할만) → RawFrame(중립 데이터 모델) → wgpu → 자체 현상 엔진
```

> LibRaw 0.22.2는 채택했다. 지원 범위는 [카메라 매트릭스](../validation/camera-matrix.md)의 실제 코퍼스로 한정하며, 배포 고지·소스 제공·기존 법무 검토는 별도 미완료 과제다.

---

## 6. 데이터 및 프라이버시 원칙

1. 사진은 사용자 디스크에만 저장 (v1 클라우드 업로드 없음)
2. AI 추론은 온디바이스 수행, 외부 API는 명시적 동의 후에만
3. 원본 파일은 읽기 전용 접근 원칙
4. 사용 통계는 옵트인, 사진 내용 절대 미포함
5. 편집 데이터는 표준 XMP 병기 가능 → "언제든 이 제품을 떠날 수 있다"는 것을 제품 약속으로 명시

---

## 7. 로드맵 개요 (상세는 별도 문서)

| 문서 | 단계와 목표 | 상태 |
|---|---|---|
| roadmap_01 | Phase 0 기반 검증 | 종료 기록. C1 수치 확보는 이월 |
| roadmap_02 | Phase 1 단일 사진 현상 | 주요 구현 종료. E2a/b·하네스 충족, E2c 판정 이월 |
| [roadmap_03](../roadmaps/roadmap_03.md) | Phase 2 라이브러리·저장·복구 | 개발 완료. 남은 실기 판정은 오너 검증으로 이관 |
| [roadmap_04](../roadmaps/roadmap_04.md) | Phase 3 기본 편집·일괄 출력·실무 작업 | 04-A~F 개발·Linux 검증 완료. Windows 실기 판정은 별도 |
| [roadmap_05](../roadmaps/roadmap_05.md) | Phase 4 Windows 베타·품질·사용성 | 05-A~E 개발·Linux 검증 완료. Windows 오너/배포 판단 별도 |
| [roadmap_06](../roadmaps/roadmap_06.md) | Phase 5 출시 후보 검증·배포 계약 | 06-A~E 개발·Linux 검증 완료. Windows/외부 출시 판정 별도 |
| [roadmap_07](../roadmaps/roadmap_07.md) | 대형 RAW 출력·Lightroom 참고 UI/workflow 개선 | 07-A~H 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_08](../roadmaps/roadmap_08.md) | 작업 재개·반복 작업 단축 | 08-A~F 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_09](../roadmaps/roadmap_09.md) | 기본 제공 사전 설정·정밀 재현 | 09-A~F 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_10](../roadmaps/roadmap_10.md) | 반복 탐색·정밀 숫자 검토 | 10-A~E 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_11](../roadmaps/roadmap_11.md) | 카메라 곡선 정밀 제어·재현 | 11-A~E 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_12](../roadmaps/roadmap_12.md) | 원본 확인 재현 기록 불러오기 | 12-A~E 개발·Linux 검증 완료. Windows 실기 별도 |
| [roadmap_13](../roadmaps/roadmap_13.md) | 재현 전후 비교·출력 조건 재사용 | 13-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_14](../roadmaps/roadmap_14.md) | 첫 사용·반복 작업 흐름 정리 | 14-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_15](../roadmaps/roadmap_15.md) | 사용자 보정 사전 설정 저장·재사용 | 15-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_16](../roadmaps/roadmap_16.md) | 사용자 사전 설정 이동·백업 | 16-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_17](../roadmaps/roadmap_17.md) | 사용자 사전 설정 탐색·반복 사용 | 17-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_18](../roadmaps/roadmap_18.md) | 일괄 보정 적용 전 검토·결과 확인 | 18-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_19](../roadmaps/roadmap_19.md) | 보정 복사 일괄 검토·결과 다시 보기 | 19-A~E 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_20](../roadmaps/roadmap_20.md) | 지속 가능한 일괄 작업 이력·복구·후속 행동 | 20-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_21](../roadmaps/roadmap_21.md) | 이동 가능한 카탈로그 작업 묶음 백업·복원 | 21-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_22](../roadmaps/roadmap_22.md) | 이동 후 원본 루트 일괄 재연결 | 22-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_23](../roadmaps/roadmap_23.md) | 재연결 후 XMP sidecar 일괄 검토·정합 | 23-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_24](../roadmaps/roadmap_24.md) | 카탈로그 정본 XMP 일괄 재구축·검증 | 24-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_25](../roadmaps/roadmap_25.md) | 카탈로그 무결성 점검·복구 보고서 | 25-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_26](../roadmaps/roadmap_26.md) | 1만 장 카탈로그 탐색·응답성 완주 | 26-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_27](../roadmaps/roadmap_27.md) | 5만 장 베타 카탈로그 확장·장시간 운용 | 27-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_28](../roadmaps/roadmap_28.md) | 수동 렌즈 보정·재현 가능한 출력 | 28-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_29](../roadmaps/roadmap_29.md) | 고정밀 TIFF 출력·색 표현과 재현 | 29-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_30](../roadmaps/roadmap_30.md) | 수동 노이즈 감소·정밀 재현 | 30-A~L 개발·Linux 검증 완료. Windows 실기 대기 |
| [roadmap_31](../roadmaps/roadmap_31.md) | 수동 선명화·출력 디테일 제어 | A~L 개발·Linux 검증 완료, 맞춤 해상도/출력 비용 한계 공개 |
| [roadmap_32](../roadmaps/roadmap_32.md) | 디테일 필터 단계 분리·원본 출력 가속 | A~L 개발·Linux 검증 완료 · Windows/Dx12 대기 |
| [roadmap_33](../roadmaps/roadmap_33.md) | 사진 중심 UI 업그레이드 | A~L 개발·Linux 검증 완료 · Windows 대기 |
| [roadmap_34](../roadmaps/roadmap_34.md) | 연속 보정·콜드 준비 응답성 | A~L 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_35](../roadmaps/roadmap_35.md) | 반복 미리보기·안정성 | A~J 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_36](../roadmaps/roadmap_36.md) | 카탈로그별 배치 저장·재개 | A~J 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_37](../roadmaps/roadmap_37.md) | 대형 RAW 원본 준비 재사용·자원 진단 | A~J 개발·Linux 검증 완료 |
| [roadmap_38](../roadmaps/roadmap_38.md) | 원본 준비 취소·출력 중 응답성 | A~J 개발·Linux 검증 완료 |
| [roadmap_39](../roadmaps/roadmap_39.md) | 출력 결과 확인·안전한 재시도 | A~J 개발·Linux 검증 완료 |
| [roadmap_40](../roadmaps/roadmap_40.md) | 혼합 작업 안정성·지원 진단 | A~J 개발·Linux 검증 완료 |
| [roadmap_41](../roadmaps/roadmap_41.md) | 원본 준비 전용 작업자 | A~J 개발·Linux 검증 완료 |
| [roadmap_42](../roadmaps/roadmap_42.md) | 준비 중 탐색과 실패 복귀 | A~J 개발·Linux 검증 완료 |
| [roadmap_43](../roadmaps/roadmap_43.md) | 원본 혼합 자원·응답 진단 | A~J 개발·Linux 검증 완료 |
| [roadmap_44](../roadmaps/roadmap_44.md) | 썸네일·큰 프리뷰와 목록 분리 | A~J 개발·Linux 검증 완료 |
| [roadmap_45](../roadmaps/roadmap_45.md) | 전체 준비·공정성·자원 진단 | A~J 개발·Linux 검증 완료 |
| [roadmap_46](../roadmaps/roadmap_46.md) | 폴더 입력 준비와 목록 분리 | 개발·Linux 검증 완료 |
| [roadmap_47](../roadmaps/roadmap_47.md) | XMP 동기화 입력 준비와 저장 응답 분리 | A~J 개발·Linux 검증 완료 |
| [roadmap_48](../roadmaps/roadmap_48.md) | XMP 대기·실패 복구와 저장 상태 | A~J 개발·Linux 검증 완료 |
| [roadmap_49](../roadmaps/roadmap_49.md) | 일괄 XMP 검토 입력과 명령 응답 | A~J 개발·Linux 검증 완료 |
| [roadmap_50](../roadmaps/roadmap_50.md) | XMP 혼합 작업 진단과 운용 검증 | A~J 개발·Linux 검증 완료 |
| [roadmap_51](../roadmaps/roadmap_51.md) | 히스토그램·카메라 룩 준비 분리 | 개발·Linux 검증 완료 |
| [roadmap_52](../roadmaps/roadmap_52.md) | 최신 히스토그램·오류/재시도 | 개발·Linux 검증 완료 |
| [roadmap_53](../roadmaps/roadmap_53.md) | 비모달 카메라 색감·명시 적용 | 개발·Linux 검증 완료 |
| [roadmap_54](../roadmaps/roadmap_54.md) | 분석 자원·공정성·회수 | 개발·Linux 검증 완료 |
| [roadmap_55](../roadmaps/roadmap_55.md) | 분석 진단·실파일 혼합 | 개발·Linux 검증 완료 |
| [roadmap_56~60](../roadmaps/roadmap_60.md) | XMP 사진별 적용·진행·복구 | 개발·Linux 검증 완료 |
| [roadmap_61~65](../roadmaps/roadmap_65.md) | 비모달 XMP 검토·편집 보호·페이지·수명 | 개발·Linux 검증 완료 |
| [roadmap_66~70](../roadmaps/roadmap_70.md) | XMP 입력 예산·원문 공유·검색/요약·자원 회수 | 개발·Linux 검증 완료 |
| [roadmap_71](../roadmaps/roadmap_71.md) | 검토 묶음·소량 DB 스냅숏 | 개발·Linux 검증 완료 |
| [roadmap_72~74](../roadmaps/roadmap_74.md) | 범위 변경·재탐색·선택 보존 확인·지원 진단 | 개발·Linux 검증 완료 |
| [roadmap_75](../roadmaps/roadmap_75.md) | 사진 중심 공통 UI·필름스트립·보정/검토 위계 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_76](../roadmaps/roadmap_76.md) | 키보드 탐색·포커스 복귀 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_77](../roadmaps/roadmap_77.md) | 페이지 범위 체크·키보드 선별 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_78](../roadmaps/roadmap_78.md) | XMP 검토 행 키보드 탐색·선택 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_79](../roadmaps/roadmap_79.md) | 작업 명령 검색 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_80](../roadmaps/roadmap_80.md) | 작업 영역 순환·키보드 통합 완주 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_81](../roadmaps/roadmap_81.md) | 현상 보정 스냅숏·A/B 비교 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_82](../roadmaps/roadmap_82.md) | 현상 기준/현재 읽기 전용 차이 검토 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_83](../roadmaps/roadmap_83.md) | 현상 기준 보정 그룹 선택 복원 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_84](../roadmaps/roadmap_84.md) | 그룹 복원 후보 미리보기 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_85](../roadmaps/roadmap_85.md) | 복원 그룹 빠른 선택 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_86](../roadmaps/roadmap_86.md) | 보정 차이 검색 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_87](../roadmaps/roadmap_87.md) | 보정 검토 보고서 복사 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_88](../roadmaps/roadmap_88.md) | 세션 기준 이름 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_89](../roadmaps/roadmap_89.md) | 보정 비교 지원 진단 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_90](../roadmaps/roadmap_90.md) | 보정 비교 작업 통합 완주 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_91](../roadmaps/roadmap_91.md) | 앱 초기값 그룹 선택 되돌리기 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_92](../roadmaps/roadmap_92.md) | 비교 도구 높이 제한·사진 공간 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_93](../roadmaps/roadmap_93.md) | 복원 검토 접기·재개·선택/후보 보존 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_94](../roadmaps/roadmap_94.md) | 비교 키보드 진입·복귀·Escape 보호 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_95](../roadmaps/roadmap_95.md) | 비교 작업 공간 통합 완주 | 개발·Linux 검증 완료 · Windows 별도 |
| [roadmap_96](../roadmaps/roadmap_96.md) | 현재 사진 보정 이력 읽기 전용 확인 | 개발·Linux 검증 완료 |
| [roadmap_97](../roadmaps/roadmap_97.md) | 이력 검색·범위·키보드 탐색 | 개발·Linux 관련 검증 완료 |
| [roadmap_98](../roadmaps/roadmap_98.md) | 선택/전체 이력 보고서 | 개발·Linux 관련 검증 완료 |
| [roadmap_99](../roadmaps/roadmap_99.md) | 선택 이력→현재 순변경 비교 | 개발·Linux 관련 검증 완료 |
| [roadmap_100](../roadmaps/roadmap_100.md) | 이력 조회 자원·작업 공간 통합 | 개발·Linux 검증 완료 |
| [roadmap_101](../roadmaps/roadmap_101.md) | 현상 undo/redo 행동의 정확한 상태 안내 | 계획 · 미착수 |

초기 6+10+8+10+10주(약 44주)는 기획 추정이며 확정 납기가 아니다. 다음 단계만 상세화하고
팀 규모·실측 작업량·Windows 오너 테스트 결과로 일정을 갱신한다. 5만 장 검증은 베타의
확장 목표이며 Phase 2의 1만 장과 구분한다.

Phase 3에서는 WB 조절·확대/팬·히스토그램·자르기/수평·undo/redo·보정 복사·JPEG와
일괄 내보내기를 우선한다. 필요한 TIFF·노이즈/렌즈 보정 수준은 v1 사용 시나리오와 함께
상세화하며, 마스크·브러시·AI를 기본 작업 완주보다 앞세우지 않는다.

> **현재 상태**: 로드맵 10~20의 반복 탐색·정밀 재현·사용자 정의·일괄 검토/이력 흐름, 로드맵 21~25의 이동·재연결·XMP 정합·무결성 경계, 26의 1만 장 탐색과 27의 제한 5만 장 가져오기·장시간 운용까지 개발·Linux 검증을 마쳤다. 28은 수동 렌즈 여섯 값·PED4/XMP·38개 정밀 입력/재현·선형 GPU 보정·타일 출력을 연결했다. 맞춤 프리뷰는 비용에 따라 축소하며 100%와 원본 출력은 유지한다. 29는 선형 float 현상·면적 축소·RGB16 sRGB ICC TIFF와 저장/재현·큐를 연결하고 실제 13종/60MP/Linux 화면을 검증했다. 30은 밝기/색 노이즈·세부 보존, PED5/XMP·41개 정밀 값/재현 v4·명시적 복사와 실제 13종/60MP/Linux 검증을 완료했다. 고ISO 통제 표본/Windows 품질은 별도 대기다. 31은 강도/반경/문턱값·PED6/XMP·44개 정밀 값/재현 v5·명시 복사와 실제 RAW/60MP 검증을 완료했다. 32는 단계 분리·가시 타일/출력 가속, 33은 사진 중심 UI, 34는 비동기 미리보기를 구현했다. 35는 동일 명세 계산 생략·수동 재준비, 36은 workspace v8 배치 재개를 개발·Linux 검증했다. 37의 원본 준비 재사용·자원 진단을 완료했다. 38~40의 원본/출력 응답성·재시도·혼합 안정성을 개발·Linux 검증했다. 41~43의 원본 전용 작업자·준비 중 탐색/복귀·혼합 진단도 개발·Linux 검증을 완료했다. 44·45의 파생 이미지 작업자·전체 준비·공정성·진단과 실제 GPU/대형 목록 검증도 완료했다. 46의 폴더 입력 준비 분리·제한 채널·취소/재개와 실제13종/5만 파일 검증도 완료했다. 47~50의 XMP 입력 준비·실패/재시작·일괄 검토·혼합 진단도 개발·Linux 검증을 완료했다. 47~50 당시 파일 최종 공개/일괄 적용과 검토 모달은 유지했다. 51~55 분석 작업자·최신 히스토그램·명시 색감 적용·자원/혼합 검증도 완료했다. 56~60에서 준비 분리·사진별 정합/재구축·진행/취소·회수/진단을 개발·Linux 검증했다. 61~65에서 후속 편집 보호·비모달 XMP 검토·100행 페이지·수명 관리를 개발·Linux 검증했다. 66~70에서 원문 자원·검색 비용을 제한하고 Linux 통합 검증을 완료했다. 71의 검토 묶음과72의 범위 변경·재탐색 안내도 개발·Linux 검증을 완료했다. 73의 선택 보존 범위 상태 확인도 개발·Linux 검증을 완료했다. 74의 범위 확인 지원 진단과75의 공통 시각 체계·사진 목록/보정/검토 UI도 개발·Linux 검증을 완료했다. 76~80의 키보드 탐색·범위 선별·XMP 검토 행·명령 검색·F6 작업 영역 이동도 개발·Linux 검증 완료다. 81의 현상 보정 스냅숏·A/B와82의 읽기 전용 차이 검토도 개발했다. 83의 그룹 선택 복원도 개발·Linux 검증을 완료했다. 84~90의 후보 비교·선택 도구·차이 검색·보고서·기준 이름·지원 진단도 개발·Linux 검증을 완료했다. 91의 초기값 그룹 되돌리기도 개발·Linux 검증을 완료했다. 92~95의 비교 작업 공간·검토 접기·키보드 보호도 개발·Linux 검증을 완료했다. 96~100의 현재 사진 보정 이력·검색/키보드·보고서·순변경 비교·조회 자원/세 탭 통합도 개발·Linux 검증을 완료했다. 다음101은 undo/redo 행동 상태 안내 계획이다. 2026-09-17 오너 요청에 따라 각 로드맵을 약30분 예상 개발 단위로 계획하고 실제 소요를 별도로 기록한다. 남은 실기 판정은
> [오너 작업](../OWNER-ACTIONS.md)에서 개발 로드맵과 별도로 추적한다. C1은 Windows
> 통과 보고 후 수치 미기록, E2c는 기준값 대기로 미판정이다. 그 둘을 완료 처리한 것은
> 아니다. [ADR-0012](../adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md), [STATUS](../STATUS.md) 참고.

---

## 8. 결정된 것 / 아직 열려있는 것

### 방향이 굳어진 것
- 로컬 우선 + 논파괴 편집 + XMP 병기 원칙
- 타일링·해상도 분리 구현, ROI·모듈 캐시는 필요성과 측정에 따라 도입
- LibRaw를 RAW 디코더 1순위로 (CDDL 라이선스 선택), rawler는 후순위
- LibRaw는 순수 추출기로만 사용, dcraw_process 미사용
- 개발은 Linux, 사용자 테스트(오너 테스트)와 1차 출시는 Windows. 단계별 오너 검증과 백엔드 확인을 수행한다 (ADR-0001·0012)
- LibRaw를 **CDDL-1.0**으로 수령 — 정적 링크 + 독점 상용 배포 가능. 선택 컴포넌트(RawSpeed/demosaic packs/DNG SDK/GPR SDK/OpenMP/LCMS) 전부 비활성 (ADR-0003)
- LibRaw는 **좁은 C ABI 심**을 통해서만 접근 — `dcraw_process()`가 심 헤더에 없어 호출 경로 자체가 존재하지 않는다 (ADR-0004)
- GPU 현상은 오프스크린·타일 단위이며 studio가 같은 GPU 디바이스로 표시한다. 총 업로드·상주량은 타일 수와 센서 영역에도 의존한다
- Phase 0 코퍼스 기준 엔진 p95 2.50ms·50~51MP 열기 약 0.87~0.97s·GPU 메모리 약 0.35GB를 기록했다. 측정 범위는 [성능 문서](../validation/phase0-benchmark.md), 최신 보정 경로는 [STATUS](../STATUS.md) 참고
- **과거 Phase 1 착수는 조건부 Go**였다(ADR-0006). 현재 주요 구현은 종료됐고 C1 수치 확보를 이월하며 Phase 2를 진행한다(ADR-0012)
- 현상 비용은 출력 픽셀 수의 영향을 크게 받지만 CFA 종류·배율·보정·자원 관리에 따라 달라진다. Phase 0의 약 1.1ms/MP를 현재 전체 UI의 상수로 사용하지 않는다
- Phase 2는 DB 정본 + XMP 동기화, 소량 작업 완주 후 1만 장 확장을 따른다 (ADR-0012)

### 미결정 (각 항목의 필요한 시점에 확정)
| # | 항목 | 비고 |
|---|---|---|
| ~~1~~ | ~~플랫폼 최종 확정~~ | **확정** → 1차 출시 타겟 Windows 10/11 x64 ([ADR-0001](../adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md)) |
| ~~2~~ | ~~1차 개발 OS~~ | **확정** → Linux Mint 22.3 (Ubuntu 24.04 기반), 기준 머신 `BENCH-A` ([ADR-0001](../adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md)) |
| 3 | 팀 구성 · 기간 · 예산 | 미확인 — **Phase 0 범위 밖.** 별도 트랙 (roadmap_01 W6) |
| 4 | 수익 모델 | 영구 라이선스 권고, 확정 아님 — **Phase 0 범위 밖.** 별도 트랙 |
| ~~5~~ | ~~RAW 디코더 최종 채택~~ | **확정 → LibRaw 0.22.2 채택** — 라이선스(CDDL-1.0, ADR-0003)·호환성([camera-matrix.md](../validation/camera-matrix.md)) 검증 완료. 단 **Nikon HE 미지원**이 확인되어 지원 범위 공표 전 오너 대응 방침 결정 필요 |
| 6 | 제품명 / 브랜딩 | 미확인 — **Phase 0 범위 밖.** 별도 트랙. ⚠️ **XMP 네임스페이스 URI가 여기에 묶여 있다** — 배포 후 변경에는 이전 URI 호환이 필요하므로 출시 전 확정 ([xmp-compatibility.md §3.1](../design/xmp-compatibility.md)) |

---

## 9. 하위 문서 지도

| 문서 | 내용 |
|---|---|
| [문서 안내](../README.md) | 현재 사실·결정·역사 기록의 읽는 순서 |
| [STATUS](../STATUS.md) | 구현 및 검증의 현재 사실 |
| [로드맵 03](../roadmaps/roadmap_03.md) | 라이브러리 개발 완료 기록 |
| [로드맵 04](../roadmaps/roadmap_04.md) | 기본 편집·일괄 출력 개발 완료 기록 |
| [로드맵 05](../roadmaps/roadmap_05.md) | 베타 준비 개발 완료 기록 |
| [로드맵 06](../roadmaps/roadmap_06.md) | 출시 후보 개발 완료·실기/외부 판정 별도 |
| [로드맵 07](../roadmaps/roadmap_07.md) | 대형 RAW 출력·사진 중심 UI/workflow 개발 완료 |
| [로드맵 08](../roadmaps/roadmap_08.md) | 작업 재개·반복 작업 단축 개발 완료 |
| [로드맵 09](../roadmaps/roadmap_09.md) | 다음 기본 제공 사전 설정·정밀 재현 계획 |
| [연구 과제](../research/research-agenda.md) | 실패·보류·미검증 과제 |
| [오너 조치](../OWNER-ACTIONS.md) | Windows 테스트·하드웨어·외부 결정 |
| [실행 안내](../guides/run-studio.md) | Windows 오너 테스트와 Linux 개발 명령 |

66~70은 검토당1만 행·baseline/파일 각각32MiB 예산과 불변 원문 공유, 검색/요약 재사용,
완료 행 해제·유휴 검토 비우기를 제공한다. 전체 RSS 예약과 검토 선택 재시작 복원은 제공하지 않는다.
[66~70 Linux 검증](../validation/xmp-review-resources.md), [Windows 안내](../guides/xmp-review-resources.md).

71은 선택 ID 직접 조회와 안정 ID의1~100장 검토 묶음을 제공한다. 다음 묶음은 명시 읽기이며
자동 적용하지 않는다. 묶음 간 최신 DB를 읽고 커서 앞 추가/충돌은 새 범위에서 재탐색한다.
[71 Linux 검증](../validation/xmp-review-batches.md), [Windows 안내](../guides/xmp-review-batches.md).

72는 묶음 읽기 시 보수적 DB 변경 안내와 처음부터 다시 조사를 제공한다.
[검증](../validation/xmp-review-rescan.md), 73은 선택 보존 상태 확인도 제공한다. [검증](../validation/xmp-scope-check.md), 74 지원 진단과75 UI도 완료했고 76~80 키보드 작업도 완료했고 81 A/B와82 차이 검토도 구현했고 83 그룹 선택 복원도 완료했고 84~100도 완료했고 다음은 [101](../roadmaps/roadmap_101.md). 외부 파일 실시간 감시는 미제공이다.

76~80의 [검증·화면](../validation/keyboard-workflow.md)과 [Windows 안내](../guides/keyboard-workflow.md)를 제공한다.
Windows IME·DPI·Dx12 판정은 오너62에서 별도로 추적한다.
