# 영속 이력과 사진 간 작업 되돌리기 — Windows 오너 안내

후속 브랜치의 DB v7 시험이다. v1 후보는 변경하지 않는다. 기존 v6 DB를 열면 백업 뒤
이행되며, 이행된 v7 DB는 기존 v1 실행본으로 열 수 없다. 먼저 별도 시험 카탈로그를 사용한다.

```powershell
git fetch origin
git switch followup/roadmap-108-110
git pull --ff-only
$env:PHOTO_CATALOG_PATH = Join-Path $env:LOCALAPPDATA 'photo-editor-dev1\roadmap-110-test.sqlite'
cargo run --release -p studio --features libraw
```

기존 LibRaw/DXC 설정은 [실행 안내](run-studio.md)를 따른다.

1. 두 사진을 가져온다. 첫 사진 노출/대비를 여러 번 바꾸고 Ctrl+Z로 한 단계 돌아간 뒤 저장한다.
   정상 종료·재시작 후 보정 이력의 현재 위치/redo와 Ctrl+Z/Y를 확인한다.
2. 이력에서 다른 시점을 선택한다. 사진/저장/출력이 그대로인지 확인한다. `선택 시점 복원 검토`
   →선택→현재 변경 값 확인→`검토한 시점 적용`을 누른다. Ctrl+Z로 적용 전으로 복귀한다.
3. 두 사진에 일괄 보정을 적용한다. Ctrl+K에서 `사진 간 작업 되돌리기`를 검색한다.
   파일명·전체 변경 값을 검토하고 체크한 저장 작업만 되돌린다. 별점/플래그는 보존되어야 한다.
4. 검토를 연 뒤 다른 앱 실행에서 한 사진을 변경/저장한다. 첫 실행에서 적용하면 해당 사진은
   충돌로 남고 다른 성공 사진만 되돌려져야 한다. `다시 검토`도 충돌을 무조건 승인하지 않는다.
5. 저장 후 작업 관리자에서 종료/재시작, 카탈로그 백업/새 경로 복원, 작업 묶음 왕복을 확인한다.
   저장 전의 미저장 입력은 강제 종료 복구 범위가 아니다. RAW 바이트는 바뀌지 않아야 한다.
6. 800×600/일반 창, 100/150/200% DPI, Tab/Space/Escape, 한글 IME/숫자 입력에서 확인한다.
   텍스트 입력 중 Ctrl+Z는 기존 입력칸 보호를 유지하고 후보/잠금에서는 명령 이유를 확인한다.

명령행 commit(`git rev-parse HEAD`), Windows/GPU/드라이버, 재현 순서와 사진별 결과를
오너73에 남긴다. Linux 자동 검사 통과는 Windows 결과를 대신하지 않는다.
