# ADR-0110 — GPU 컨텍스트 생성·해제의 프로세스 전역 직렬화

- 날짜: 2026-09-23
- 상태: 채택
- 관련: [117](../roadmaps/roadmap_117.md), [research-agenda 110](../research/research-agenda.md#110-저장-통합과-검증-실패-기록)

## 배경

studio 기본 병렬 검사의 SIGSEGV가 원인 미확보로 남아 있었다. systemd-coredump에 남은
2026-09-20 코어의 스택은 한 스레드가 `vkCreateInstance` 안에서 NVIDIA ICD를 `dlopen`하는 동안
다른 스레드의 `vkEnumerateInstanceExtensionProperties`가 null 함수 포인터(0x0)를 호출한 것이었다
(Vulkan 로더 1.3.275, 드라이버 535.309.01). 8스레드 동시 생성·해제 재현 검사는 수정 전 19회째에
**교착**을 냈다. 코어 덤프에서 여러 스레드가 `vkDestroyInstance`의 로더 뮤텍스를, 한 스레드가
`vkDestroyDevice` 안의 드라이버 내부 스레드 join을 기다렸다.

## 결정

`photo_gpu::GpuContext::new`의 인스턴스 생성~디바이스 요청과 `Drop`의 큐·디바이스·어댑터·인스턴스
해제를 하나의 전역 `Mutex`로 직렬화한다. 핸들은 `ManuallyDrop`으로 두어 락 안에서 놓는다.
GPU 사용(제출·대기)은 락을 잡지 않는다. 회귀 검사 `concurrent_context`가 8스레드×6회 동시
생성·제출·해제를 수행한다.

## 검토한 대안

- 테스트를 단일 스레드로만 실행: 앱의 작업자 스레드 경합을 막지 못하고 원인을 숨겨 기각.
- 프로세스 전체에서 컨텍스트 하나만 공유: 테스트 격리와 기존 수명 설계를 크게 바꿔 기각.
- 드라이버/로더 갱신: 개발 머신에서 불가(sudo). 오너 PC의 Windows 드라이버에도 같은 가정을 할 수 없다.

## 결과

수정 후 재현 검사 30/30 통과(148초, 회당 60초 제한). 앱은 컨텍스트를 한 번 만들므로 시작 비용
변화는 없다. 컨텍스트보다 오래 사는 텍스처·파이프라인이 마지막 참조를 쥐면 그 해제는 락 밖에서
일어날 수 있어, 호출 측은 GPU 자원을 먼저 놓아야 한다. 이전 surface 종료 SIGSEGV(03-D)가 같은
원인이었는지는 스택이 없어 단정하지 않는다.
