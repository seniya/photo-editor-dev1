# ADR-0022: Windows CI 중단과 오너 PC 검증

- 날짜: 2026-09-06
- 상태: Accepted — Windows 중단 유지. Linux CI 유지·결제 조치는 [ADR-0025](ADR-0025-CI-중단과-로컬-Linux-검증.md)로 대체

## 배경

GitHub Actions 실행 33999806748은 계정 결제/지출 한도 안내로 Linux/Windows 8개 잡 모두
시작 전에 차단됐다. 오너는 Windows CI의 의미를 확인한 뒤 앞으로 실행하지 않도록 요청했다.
이는 계정 문제가 해소되면 자동 재개하는 일시 보류가 아니다.

## 결정

- GitHub Actions에서 Windows 기본 빌드·테스트 매트릭스 항목, LibRaw Windows 잡,
  D3D12 Windows 잡을 제거한다. Windows 잡이 포함된 과거 실행도 재실행하지 않는다.
- Linux의 포매팅·기본 빌드/테스트·core wasm32·LibRaw·Vulkan 5개 잡은 유지한다.
- Windows 검증은 오너 PC에서 진행하고 안내는 Windows/PowerShell 기준으로 제공한다.
  실제 실행 결과가 없으면 미검증으로 기록한다.
- 다른 Windows CI 서비스나 self-hosted runner를 자동 도입하지 않는다.
- 계정 차단은 Linux에도 발생한 기록이므로 OWNER-ACTIONS #11은 Linux CI 범위로 유지한다.
  Windows CI를 위해 결제나 지출 한도 변경을 요청하지 않는다.

ADR-0001 D4-3, ADR-0002 D4와 ADR-0020의 CI 변경 유예 중 Windows 범위를 대체한다.
기존 Windows 통과·실패 기록은 당시 이력으로 보존한다.

## 검토한 대안

- 결제/한도 해소 뒤 Windows CI 재개: 앞으로 실행하지 말라는 요청과 맞지 않는다.
- 다른 서비스나 self-hosted Windows runner 도입: 요청하지 않은 자동 검사와 관리 비용을 만든다.
- Linux CI도 중단: 이번 요청 범위를 넘으므로 유지한다.

## 예상 결과

GitHub에서 Windows 자동 검사 잡을 생성하지 않는다. Windows 전용 컴파일·LibRaw·D3D12
회귀는 오너 PC 검증 전까지 발견되지 않을 수 있다. Linux 통과를 Windows 통과로 기록하지 않는다.
Windows 오너 테스트 절차와 제품 로드맵의 다음 기능 순서는 유지한다.
