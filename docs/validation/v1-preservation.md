# v1 데이터 보존 검증 — 로드맵102

2026-09-19. R2/R3의 Linux 자동 검사와 Windows 실기를 분리한다.
제품 저장 구현은 변경하지 않았다. 아래 기존 회귀를 대조하고 두 사진 통합 검사를 추가했다.
실행 결과/시간은 [102~105 작업 기록](../state/20260919_230927.md)에 남긴다.

| 계약 | 자동 근거 (파일 · 테스트) | Windows 잔여 |
|---|---|---|
| 사진별 편집/선별·정상 종료 | `crates/catalog/tests/persistence.rs` · `restart_preserves_exact_edits_selection_and_sync_intent`, `apps/studio/src/session_tests.rs` · `normal_close_waits_for_durable_edit` | W1/W2 실제 RAW와 재실행 |
| 트랜잭션 실패·강제 종료 | persistence · `sync_failure_rolls_back_whole_save`, `process_exit_recovers_committed_state` | W2 NTFS 잠금·강제 종료 시점 기록 |
| pending XMP·외부 변경 | `crates/catalog/tests/xmp_sync.rs` · `restart_recovers_replace_before_database_acknowledgement`, `prepared_sync_rechecks_external_document_before_publication`, `stale_sync_request_cannot_clear_newer_pending_edit` | W2 파일 잠금 해제 뒤 재시도 |
| 늦은 응답·저장 충돌 | session_tests · `save_conflict_keeps_window_and_unsaved_values`, `nonmodal_xmp_apply_then_later_edit_saves_against_new_revision` | W2 오류 표시와 사용자 재개 |
| 재연결·백업·묶음 | `crates/catalog/tests/recovery.rs` · `batch_relink_rejects_late_change_without_partial_commit`, session_tests · `bundle_backup_waits_for_edit_and_restores_through_worker` | W2 외장 디스크·별도 폴더 복원 |
| 비교·이력 읽기 보호 | session_tests · `history_review_preserves_candidate_save_and_single_undo`, `snapshot_initial_save_export_undo_and_baseline_preservation` | W3 실제 화면/출력 |
| 두 사진 후보→출력 명세→적용/undo/redo→재시작 | session_tests · **`release_candidate_export_and_restart_preserve_two_photos`** | W3 JPEG/PNG/TIFF 실제 파일·원본/기존 출력 해시 |

새 검사는 후보를 표시하면서 일괄 출력에 현재 두 사진의 서로 다른 명세가 전달되는지,
후보 적용이 한 번의 undo/redo로 복원되고 재시작 뒤 별점/명세가 분리되는지,
다른 사진의 revision과 두 원본 바이트가 그대로인지 확인한다. 출력 큐 명세 검사이므로
실제 인코딩/ICC/NTFS 성공으로 확대하지 않는다. 기존 실제 RAW/GPU 검사와 함께 해석한다.

이번 조사에서 재현된 제품 데이터 손실/P0·P1은 없다. 미실행 Windows 오류 시나리오까지
무결함으로 확정한 것은 아니다. 실행 가능한 [통합 절차](../guides/v1-owner-validation.md)를
준비했으며 오너10/12/16/24/28~33/46/49~60/63~69 결과를 기다린다.
