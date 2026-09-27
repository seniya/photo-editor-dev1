# ADR-0122 — GPU 자원 해제 순서의 명시(`release_with`)

- 날짜: 2026-09-24
- 상태: 채택 (예방 조치 — 결함 재현 없음)
- 관련: [roadmap_121](../roadmaps/roadmap_121.md) B3, [ADR-0110](ADR-0110-GPU-컨텍스트-수명-직렬화.md),
  [ADR-0116](ADR-0116-프로세스-공용-wgpu-인스턴스.md)

## 배경

ADR-0110은 컨텍스트 생성·해제를 전역 수명 락으로 직렬화했지만 한 가지를 남겼다. wgpu 자원(텍스처·
파이프라인·서피스)은 디바이스를 참조 계수로 붙잡으므로, 컨텍스트를 먼저 놓으면 실제 `vkDestroyDevice`는
나중에 마지막 자원을 놓는 곳에서 **락 밖**으로 일어난다. 호출 측이 "자원을 먼저 놓는다"는 규칙만 있었다.

코드를 확인하니 규칙이 지켜지지 않는 곳이 둘 있었다.
- studio `App`: `ctx` 필드가 `pipeline`·`live`(서피스·egui 렌더러)·`photo`보다 먼저 선언돼 종료 시 먼저 해제된다.
  그 순간 썸네일·출력 작업자는 자기 컨텍스트를 만들거나 해제하고 있을 수 있다.
- 출력·썸네일 작업자 `ThumbnailRenderer`의 `Option<(GpuContext, DevelopPipeline)>`: 튜플은 앞 요소부터 해제된다.

## 결정

- `GpuContext::release_with(self, dependents)`: 수명 락을 잡은 채 `dependents`를 먼저 놓고 컨텍스트 핸들을 놓는다.
  `Drop`과 같은 해제 본체(`release_handles`)를 쓰며 `released` 표시로 두 번째 해제를 막는다. 복제본이 남으면
  참조 수만 줄고, 마지막 복제본의 해제가 같은 방식으로 락 안에서 디바이스를 파괴한다.
- studio `App`에 `Drop`을 두어 `live`·`pipeline`·`photo`를 `release_with`로 놓는다. `ThumbnailRenderer`도
  `Drop`에서 파이프라인(현상·선형)을 `release_with`로 놓는다. 미리보기 작업자 스레드는 지역 자원이 캡처한
  컨텍스트 복제본보다 먼저 해제되어 이미 순서가 맞다. CLI 앱은 지역 변수 역순 해제로 순서가 맞다.
- 필드·튜플 순서에 기대지 않는다. 새 GPU 자원 소유자는 `release_with`로 해제 순서를 명시한다.

## 재현 시도

`unordered_release_reproduction_probe`(ignored): 8스레드 중 4개가 자원을 가진 컨텍스트를 **잘못된 순서**(컨텍스트
먼저, 자원이 락 밖에서 마지막 참조 해제)로 놓고 4개가 동시에 컨텍스트를 만들고 해제한다. Linux GTX 1070/NVIDIA 535에서
40라운드(27초)·200라운드(135초), 락 밖 디바이스 파괴 합계 960회에서 교착·충돌 0건이었다. ADR-0110의 교착은
`vkDestroyInstance` 로더 뮤텍스와 `vkDestroyDevice`의 조합이었고, ADR-0116 이후 인스턴스는 파괴하지 않으므로 그 조합이
사라졌을 가능성이 있다. **따라서 이 결정은 재현된 결함의 수정이 아니라 예방이다.** Windows D3D12 드라이버에 같은 가정을
할 수 없다는 점과, 해제 순서를 코드로 드러내는 비용이 작다는 점을 근거로 채택했다.

## 검토한 대안

- 필드 순서만 바꾸기(`ctx`를 마지막 필드로): 해제 순서가 선언 위치라는 보이지 않는 규칙에 묶이고 검사로 지키기 어렵다. 기각.
- 모든 자원이 컨텍스트 토큰을 쥐고 마지막 토큰에서 디바이스를 놓기: wgpu 밖(egui-wgpu 렌더러 등) 자원을 덮지 못한다. 기각.
- 디바이스를 프로세스 끝까지 놓지 않기: 검사 하네스가 컨텍스트를 수백 개 만들어 드라이버 자원이 쌓인다. 기각.
- 아무것도 하지 않기(재현 실패를 근거로): 재현 실패는 안전의 증거가 아니며 Windows 드라이버는 다르다. 기각.

## 결과

단위 검사(`release_with_drops_dependents_inside_lifecycle_lock`: 의존 자원 해제 순간 락이 잡혀 있음, 복제본 계속 사용 가능)와
동시성 검사(`release_with_keeps_device_destruction_serialized_under_churn`)를 추가했다. `App`이 `Drop`을 갖게 되어 테스트의
필드 이동(`app.current.unwrap()`) 4곳을 `take()`/`as_ref()`로 바꿨다. 앱 동작은 바뀌지 않는다. Windows 종료 경로 확인은
후속 Windows 안내의 일반 실행·종료 확인에 포함된다.
