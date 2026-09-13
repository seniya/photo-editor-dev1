# XMP 저장·검토·재시작 — Windows 오너 안내

[47](../roadmaps/roadmap_47.md)~[50](../roadmaps/roadmap_50.md)의 오너 실기 절차다.
[Linux 검증](../validation/xmp-scheduling.md)과 구분한다. 기존 Dx12 시작 성공을 이 검사의
통과로 대신하지 않는다. 기존 LibRaw 개발 환경에서 PowerShell로 실행한다.

```powershell
git pull --ff-only
cargo build --release -p studio --features libraw
.\target\release\studio.exe --version
.\target\release\studio.exe
```

환경 준비는 [실행 안내](run-studio.md)를 따른다. 테스트용 카탈로그와 Sony α7 IV ARW
복사본을 사용한다. XMP 자동 동기화는 카탈로그 저장과 별도다.

1. 두 사진을 번갈아 보정·저장한다. DB 저장 완료 뒤 XMP 대기·완료를 구분하고,
   이후 보정을 과거 동기화 결과가 덮거나 저장 완료로 잘못 표시하는지 확인한다.
2. XMP가 준비되는 동안 페이지·검색·원본 열기·썸네일·출력을 사용한다. 지원 보고서의
   `xmp_workload`와 `command_metrics`를 저장한다. `last_prepare_ms`는 입력 읽기·병합,
   `last_publish_ms`는 최종 재대조·파일 공개·재파싱·DB 완료 경과이며 전체 창 지연이 아니다.
3. 정상 종료 후 같은 카탈로그를 다시 연다. 보정·선별은 종료 전 DB에 저장되고, 남은 XMP
   대기는 재시작에서 처리된다. 종료 직후 모든 XMP 파일이 최신임을 보장하지 않는다.
4. 테스트 XMP를 외부 편집하거나 읽기 전용으로 바꾼 뒤 저장한다. DB 편집은 보존하고
   충돌/실패를 표시하며 다른 사진은 저장 가능해야 한다. 원인을 해결한 뒤 해당 사진의
   XMP 재시도를 사용한다. 외부 편집 충돌은 검토에서 선택하며 무조건 덮어쓰지 않는다.
5. XMP 일괄 정합·재구축 검토를 실행하고 취소 후 다시 검토한다. 기존 모달 창을 유지한다.
   파일 검토가 비동기로 진행돼도 최종 반영 전에는 revision·외부 원문을 다시 검사한다.
   취소한 결과가 뒤늦게 성공으로 나타나거나 복원한 다른 카탈로그에 적용되면 보고한다.
6. NTFS 잠금·외장 드라이브 오류는 복사본에서 확인한다. 단일 OS read와 최종 fsync는
   강제로 중단하지 않아 종료/공개가 기다릴 수 있다. 오류 해결 뒤 재시작·재시도를 확인한다.

버전·Windows/드라이버·Dx12 또는 Vulkan·파일 수와 실패 단계를 보고한다. 작업 관리자
RAM과 진단의 활성1/경과를 구분한다. 활성1은 자동 XMP 준비 슬롯이며 일괄 검토의 최대
네 읽기 작업자, RAW/GPU/전체 프로세스 메모리를 포함하는 상한이 아니다.
