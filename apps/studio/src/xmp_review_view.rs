//! XMP 원문을 복제하지 않고 표시 행만 제한하는 두 검토 창의 공통 탐색 상태.

const PAGE_SIZE: usize = 100;

/// 실제 머리글 높이를 제외하고 제목/여백과 최대 세 줄 후속 행동 공간을 확보한다.
pub fn body_height(ui: &egui::Ui, screen_height: f32) -> f32 {
    let header = ui.cursor().top() - ui.min_rect().top();
    (screen_height - header - 200.0).max(60.0)
}

/// 검색과 필터는 표시만 바꾸며 사진별 적용 선택에는 영향을 주지 않는다.
#[derive(Default)]
pub struct View {
    query: String,
    current: Option<usize>,
    navigation_id: Option<egui::Id>,
    enter: bool,
    reveal: bool,
    command: Option<(usize, egui::Key)>,
    problems_only: bool,
    selected_only: bool,
    page: usize,
    paths: Vec<String>,
    searched_query: Option<String>,
    query_matches: Vec<bool>,
    scratch: Vec<usize>,
    indices: std::sync::Arc<[usize]>,
}

impl View {
    /// 명시적인 결과 진입은 검색어와 선택을 보존하고 다음 가시 탐색 컨트롤로 옮긴다.
    pub fn focus_rows(&mut self) {
        self.enter = true;
        self.reveal = true;
    }

    /// 검색·필터 변경 시 첫 페이지로 돌아가 표시 범위를 예측 가능하게 유지한다.
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("사진 검색");
            let mut changed = ui
                .add(
                    crate::theme::field(egui::TextEdit::singleline(&mut self.query))
                        .id(ui.make_persistent_id("review-search"))
                        .desired_width(160.0)
                        .hint_text("파일명 · 경로"),
                )
                .changed();
            if ui.button("검토 행으로 이동").clicked() {
                self.focus_rows();
            }
            changed |= ui.checkbox(&mut self.problems_only, "문제만").changed();
            changed |= ui.checkbox(&mut self.selected_only, "선택만").changed();
            if changed {
                self.page = 0;
                self.current = None;
            }
        });
    }

    /// 검토 교체 때 View도 교체한다. 경로 정규화와 검색은 조건 변경 때만 수행한다.
    /// 선택/문제 상태는 매 프레임 읽어 페이지 밖 선택 변경도 즉시 반영한다.
    pub fn matching<'a>(
        &mut self,
        rows: impl Iterator<Item = (usize, &'a std::path::Path, bool, bool)>,
    ) -> std::sync::Arc<[usize]> {
        let query = self.query.trim().to_lowercase();
        let changed = self.searched_query.as_ref() != Some(&query);
        if changed {
            self.page = 0;
        }
        self.scratch.clear();
        for (slot, (index, path, problem, selected)) in rows.enumerate() {
            let matches = if query.is_empty() {
                true
            } else {
                if self.paths.len() <= slot {
                    self.paths.push(path.to_string_lossy().to_lowercase());
                    self.query_matches.push(self.paths[slot].contains(&query));
                } else if changed {
                    self.query_matches[slot] = self.paths[slot].contains(&query);
                }
                self.query_matches[slot]
            };
            if matches && (!self.problems_only || problem) && (!self.selected_only || selected) {
                self.scratch.push(index);
            }
        }
        self.searched_query = Some(query);
        if self.indices.as_ref() != self.scratch.as_slice() {
            self.indices = self.scratch.as_slice().into();
        }
        if changed
            || !self
                .current
                .is_some_and(|index| self.indices.contains(&index))
        {
            self.reveal |= self.current.is_some();
            self.current = self.indices.first().copied();
            self.page = 0;
        }
        self.indices.clone()
    }

    /// 필터 결과가 줄어도 페이지를 유효 범위로 제한하고 최대 100행만 반환한다.
    fn range(&mut self, count: usize) -> std::ops::Range<usize> {
        self.page = self.page.min(count.saturating_sub(1) / PAGE_SIZE);
        let start = self.page * PAGE_SIZE;
        start..(start + PAGE_SIZE).min(count)
    }

    /// 페이지 이동 버튼은 행 스크롤 밖에 두고 필터 밖 선택이 유지됨을 알린다.
    pub fn page<'a>(
        &mut self,
        ui: &mut egui::Ui,
        indices: &'a [usize],
        rebuild: bool,
    ) -> &'a [usize] {
        self.range(indices.len());
        self.command = None;
        let focused = self
            .navigation_id
            .is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        if focused
            && ui.is_enabled()
            && !crate::command_palette::is_open(ui.ctx())
            && !crate::workspace_keyboard::help_open(ui.ctx())
            && !indices.is_empty()
        {
            let position = self
                .current
                .and_then(|index| indices.iter().position(|i| *i == index))
                .unwrap_or(0);
            let last = indices.len() - 1;
            for (key, next) in [
                (egui::Key::ArrowUp, position.saturating_sub(1)),
                (egui::Key::ArrowDown, (position + 1).min(last)),
                (egui::Key::Home, 0),
                (egui::Key::End, last),
                (egui::Key::PageUp, position.saturating_sub(PAGE_SIZE)),
                (egui::Key::PageDown, (position + PAGE_SIZE).min(last)),
            ] {
                if crate::workspace_keyboard::pressed(ui.ctx(), key, egui::Modifiers::NONE) {
                    self.current = Some(indices[next]);
                    self.page = next / PAGE_SIZE;
                    self.reveal = true;
                    break;
                }
            }
            let keys: &[egui::Key] = if rebuild {
                &[egui::Key::Space]
            } else {
                &[egui::Key::C, egui::Key::E, egui::Key::S]
            };
            for &key in keys {
                if crate::workspace_keyboard::pressed(ui.ctx(), key, egui::Modifiers::NONE) {
                    self.command = self.current.map(|index| (index, key));
                    break;
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("이전 100장"))
                .clicked()
            {
                self.page -= 1;
                self.current = indices.get(self.page * PAGE_SIZE).copied();
                self.reveal = true;
            }
            ui.label(format!(
                "{} / {} 페이지 · 표시 대상 {}장",
                self.page + 1,
                indices.len().div_ceil(PAGE_SIZE).max(1),
                indices.len()
            ));
            if ui
                .add_enabled(
                    (self.page + 1) * PAGE_SIZE < indices.len(),
                    egui::Button::new("다음 100장"),
                )
                .clicked()
            {
                self.page += 1;
                self.current = indices.get(self.page * PAGE_SIZE).copied();
                self.reveal = true;
            }
        });
        let position = self
            .current
            .and_then(|index| indices.iter().position(|i| *i == index))
            .map(|i| i + 1)
            .unwrap_or(0);
        let response = ui.add_enabled(
            !indices.is_empty(),
            egui::Button::new(format!("검토 키보드 탐색 · {position} / {}", indices.len())),
        );
        self.navigation_id = Some(response.id);
        if (self.enter || response.clicked()) && response.enabled() {
            response.request_focus();
            self.enter = false;
        }
        crate::workspace_keyboard::lock_arrows(&response);
        ui.weak(if rebuild {
            "↑↓ · Home/End · PageUp/Down: 탐색 · Space: 현재 행 포함 전환"
        } else {
            "↑↓ · Home/End · PageUp/Down: 탐색 · C/E/S: 카탈로그/외부/건너뛰기"
        });
        ui.weak(
            "검색·페이지 밖 선택도 적용 대상에 포함됩니다. 실제 반영은 아래 버튼으로 실행합니다.",
        );
        &indices[self.range(indices.len())]
    }

    /// 현재 행만 강조하고 명시 이동 때만 스크롤한다. 행 클릭은 파일 변경 없이 탐색만 한다.
    pub fn row(&mut self, ui: &mut egui::Ui, index: usize, label: String) {
        let response = ui.selectable_label(self.current == Some(index), label);
        if response.clicked() {
            self.current = Some(index);
            self.enter = true;
        }
        if self.reveal && self.current == Some(index) {
            response.scroll_to_me(Some(egui::Align::Center));
            self.reveal = false;
        }
    }

    /// 키는 검토 선택만 바꾸며 실행 가능 여부는 각 행의 기존 계약으로 다시 확인한다.
    pub fn take_command(&mut self) -> Option<(usize, egui::Key)> {
        self.command.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 같은 1만 경로·검색어로 기존 매프레임 변환과 캐시 경로를 비교한다. 창 지연 측정은 아니다.
    #[test]
    #[ignore = "release 1만 경로 반복 검색 측정"]
    fn repeated_search_resources_probe() {
        let paths = (0..10_000)
            .map(|i| {
                std::path::PathBuf::from(format!(
                    "D:/사진/아주 긴 여행 사진 보관 경로/2026/IMG_{i:05}.ARW"
                ))
            })
            .collect::<Vec<_>>();
        let mut view = View {
            query: "IMG_000".into(),
            ..Default::default()
        };
        let rows = || {
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.as_path(), false, false))
        };
        let started = std::time::Instant::now();
        let first = view.matching(rows());
        let cold = started.elapsed();
        let mut legacy = Vec::new();
        let mut cached = Vec::new();
        for _ in 0..100 {
            let started = std::time::Instant::now();
            let query = view.query.trim().to_lowercase();
            let result = paths
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    p.to_string_lossy()
                        .to_lowercase()
                        .contains(&query)
                        .then_some(i)
                })
                .collect::<Vec<_>>();
            legacy.push(started.elapsed().as_secs_f64() * 1000.);
            assert_eq!(result, first.as_ref());
            let started = std::time::Instant::now();
            let result = view.matching(rows());
            cached.push(started.elapsed().as_secs_f64() * 1000.);
            assert!(std::sync::Arc::ptr_eq(&first, &result));
        }
        legacy.sort_by(f64::total_cmp);
        cached.sort_by(f64::total_cmp);
        let path_bytes: usize = view.paths.iter().map(|p| p.capacity()).sum();
        println!(
            "xmp_search_10k cold_ms={:.3} legacy_p95_ms={:.3} cached_p95_ms={:.3} path_capacity_bytes={path_bytes} matches={}",
            cold.as_secs_f64() * 1000.,
            legacy[94],
            cached[94],
            first.len()
        );
    }

    /// 1만 행의 반복 검색은 같은 결과 할당을 재사용하고 선택 변경은 즉시 반영한다.
    #[test]
    fn cached_search_reuses_result_and_tracks_selection_changes() {
        let paths = (0..10_000)
            .map(|i| std::path::PathBuf::from(format!("D:/사진/IMG_{i:05}.ARW")))
            .collect::<Vec<_>>();
        let mut view = View {
            query: "img_000".into(),
            ..Default::default()
        };
        let rows = |selected: usize| {
            paths
                .iter()
                .enumerate()
                .map(move |(i, path)| (i, path.as_path(), i % 2 == 0, i == selected))
        };
        let first = view.matching(rows(0));
        assert_eq!(first.len(), 100);
        assert!(std::sync::Arc::ptr_eq(&first, &view.matching(rows(0))));
        assert_eq!(view.paths.len(), 10_000);
        view.selected_only = true;
        assert_eq!(view.matching(rows(2)).as_ref(), &[2]);
        assert_eq!(view.matching(rows(4)).as_ref(), &[4]);
        view.problems_only = true;
        assert!(view.matching(rows(3)).is_empty());
        view.selected_only = false;
        view.query = "9999".into();
        assert!(view.matching(rows(0)).is_empty());
        view.problems_only = false;
        assert_eq!(view.matching(rows(0)).as_ref(), &[9999]);
        view.query.clear();
        assert_eq!(view.matching(rows(0)).len(), 10_000);
        // 새 검토는 같은 행 수라도 경로 색인을 새로 만든다.
        view = View {
            query: "replacement".into(),
            ..Default::default()
        };
        assert_eq!(
            view.matching([(0, std::path::Path::new("replacement.ARW"), false, false)].into_iter())
                .as_ref(),
            &[0]
        );
    }

    /// 1만 행과 빈 결과·끝 페이지 축소에서도 표시 상한과 정확한 범위를 보존한다.
    #[test]
    fn ten_thousand_rows_are_bounded_and_shrink_safely() {
        let mut view = View::default();
        assert_eq!(view.range(10_000), 0..100);
        view.page = 99;
        assert_eq!(view.range(10_000), 9900..10_000);
        assert_eq!(view.range(101), 100..101);
        assert_eq!(view.range(0), 0..0);
        assert_eq!(view.page, 0);
    }

    /// 검색은 대소문자·한글 경로를 처리하며 문제와 선택 필터의 교집합만 반환한다.
    #[test]
    fn search_problem_and_selection_filters_intersect() {
        let mut view = View {
            query: "  사진.ARW ".into(),
            ..Default::default()
        };
        let rows = || {
            [
                (0, std::path::Path::new("D:/사진.arw"), true, true),
                (1, std::path::Path::new("D:/사진.ARW"), false, true),
                (2, std::path::Path::new("D:/사진.ARW"), true, false),
                (3, std::path::Path::new("D:/other.DNG"), true, true),
            ]
            .into_iter()
        };
        assert_eq!(view.matching(rows()).as_ref(), &[0, 1, 2]);
        view.problems_only = true;
        assert_eq!(view.matching(rows()).as_ref(), &[0, 2]);
        view.selected_only = true;
        assert_eq!(view.matching(rows()).as_ref(), &[0]);
    }
}

/// 세션 동안 두 창이 각각 보존하는 고정 크기 진단. 원문·경로·오류 문자열은 없다.
#[derive(Default)]
struct CheckMetrics {
    requested: u64,
    succeeded: u64,
    failed: u64,
    cancelled: u64,
    invalidated: u64,
    discarded: u64,
    started: Option<std::time::Instant>,
    last_elapsed: Option<std::time::Duration>,
}

impl CheckMetrics {
    /// 수락한 요청의 UI 처리 경과만 기록하며 writer 실행 시간과 구분한다.
    fn finish(&mut self) {
        self.last_elapsed = self.started.take().map(|at| at.elapsed());
    }
}

/// 성공한 재탐색까지 보존하는 전체 범위의 보수적 재조사 안내.
#[derive(Default)]
pub struct RangeNotice {
    metrics: CheckMetrics,
    token: Option<[u64; 2]>,
    changed: bool,
    checking: Option<u64>,
    checked: Option<std::time::SystemTime>,
    check_error: Option<String>,
}

impl RangeNotice {
    /// 검토/카탈로그 상태만 비우고 세션 진단과 진행 중 무효화 횟수는 보존한다.
    pub fn reset(&mut self) {
        self.invalidate_check();
        let metrics = std::mem::take(&mut self.metrics);
        *self = Self {
            metrics,
            ..Default::default()
        };
    }

    /// 지원 보고서 미리보기와 저장이 같은 경로 없는 두 창 요약을 사용한다.
    pub fn report(&self, rebuild: bool) -> String {
        let m = &self.metrics;
        let elapsed = m.last_elapsed.map_or_else(
            || "none".into(),
            |d| format!("{:.3}", d.as_secs_f64() * 1000.),
        );
        format!(
            "xmp_scope_check kind={} requested={} succeeded={} failed={} cancelled={} invalidated={} discarded={} active={} last_ui_elapsed_ms={} (session; DB marker only; not writer time/file watching)",
            if rebuild { "rebuild" } else { "reconcile" },
            m.requested,
            m.succeeded,
            m.failed,
            m.cancelled,
            m.invalidated,
            m.discarded,
            self.checking.is_some(),
            elapsed
        )
    }

    /// 명시 취소는 수명 무효화와 따로 세며 이미 큐에 보낸 DB 명령은 중단하지 않는다.
    fn cancel_check(&mut self) {
        if self.checking.take().is_some() {
            self.metrics.cancelled = self.metrics.cancelled.saturating_add(1);
            self.metrics.finish();
        }
    }

    /// 요청 번호는 검토/카탈로그가 초기화되어도 재사용하지 않는다.
    pub fn begin_check(&mut self) -> Option<u64> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if self.token.is_none() || self.checking.is_some() {
            return None;
        }
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.checking = Some(id);
        self.metrics.requested = self.metrics.requested.saturating_add(1);
        self.metrics.started = Some(std::time::Instant::now());
        self.check_error = None;
        Some(id)
    }

    /// 적용/재조사 시작과 취소는 진행 중 확인 응답을 무효화한다.
    pub fn invalidate_check(&mut self) {
        if self.checking.take().is_some() {
            self.metrics.invalidated = self.metrics.invalidated.saturating_add(1);
            self.metrics.finish();
        }
    }

    /// 해당 요청의 결과만 반영하며 실패는 기존 변경 안내와 성공 시점을 보존한다.
    pub fn checked(&mut self, id: u64, result: Result<[u64; 2], String>) {
        if self.checking != Some(id) {
            self.metrics.discarded = self.metrics.discarded.saturating_add(1);
            return;
        }
        self.checking = None;
        self.metrics.finish();
        match result {
            Ok(token) => {
                self.metrics.succeeded = self.metrics.succeeded.saturating_add(1);
                self.changed |= self.token.is_some_and(|previous| previous != token);
                self.checked = Some(std::time::SystemTime::now());
                self.check_error = None;
            }
            Err(error) => {
                self.metrics.failed = self.metrics.failed.saturating_add(1);
                self.check_error = Some(error);
            }
        }
    }

    /// 명시 확인과 로컬 취소를 제공하며 프레임마다 DB를 읽지 않는다.
    pub fn controls(&mut self, ui: &mut egui::Ui, enabled: bool) -> bool {
        let mut request = false;
        ui.horizontal_wrapped(|ui| {
            if self.checking.is_some() {
                ui.label("범위 상태 확인 중…");
                if ui.button("상태 확인 취소").clicked() {
                    self.cancel_check();
                }
            } else {
                request = ui
                    .add_enabled(enabled, egui::Button::new("범위 상태 확인"))
                    .clicked();
            }
            if let Some(at) = self.checked {
                ui.weak(format!(
                    "마지막 확인 {}초 전 · DB 표식만 확인",
                    at.elapsed().unwrap_or_default().as_secs()
                ));
            }
        });
        if let Some(error) = &self.check_error {
            ui.label(format!(
                "범위 확인 실패: {error} · 다시 확인할 수 있습니다."
            ));
        }
        request
    }

    /// 성공한 처음 요청은 기준을 바꾸고 후속 요청은 같은 건수의 변경도 감지한다.
    pub fn inventoried(&mut self, page: Option<&photo_catalog::XmpReviewPage>) {
        self.invalidate_check();
        self.checked = None;
        self.check_error = None;
        let Some(page) = page else {
            self.reset();
            return;
        };
        if page.after.is_none() {
            self.changed = false;
        } else {
            self.changed |= self.token.is_some_and(|token| token != page.change_token);
        }
        self.token = Some(page.change_token);
    }

    /// 부분 적용·취소·오류도 DB를 바꿀 수 있어 전체 범위를 다시 조사하도록 안내한다.
    pub fn applied(&mut self) {
        self.invalidate_check();
        self.changed |= self.token.is_some();
    }

    /// 실시간 파일 감시가 아니라 요청 시점의 보수적 DB 변경 관찰임을 명시한다.
    pub fn label(&self) -> &'static str {
        if self.changed {
            "DB 변경 또는 적용 시도 이후입니다. 커서 앞 누락 확인을 위해 처음부터 다시 조사하세요."
        } else {
            "DB 표식은 묶음 읽기·명시 확인 시점의 관찰입니다. 사진 추가·삭제·외부 XMP 변경 후 처음부터 다시 조사하세요."
        }
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;

    /// 요청 종결·중복·늦은 실패는 서로 구분하며 민감한 오류와 표식은 보고하지 않는다.
    #[test]
    fn xmp_scope_metrics_count_terminals_and_preserve_session() {
        let mut notice = RangeNotice::default();
        assert!(notice.begin_check().is_none());
        notice.token = Some([123456789, 987654321]);
        let success = notice.begin_check().unwrap();
        assert!(notice.begin_check().is_none());
        notice.checked(success, Ok([123456789, 987654321]));
        let failure = notice.begin_check().unwrap();
        notice.checked(
            failure,
            Err("D:/private/secret.ARW <xmp>private</xmp>".into()),
        );
        let cancelled = notice.begin_check().unwrap();
        notice.cancel_check();
        notice.cancel_check();
        notice.checked(cancelled, Err("late private".into()));
        let invalidated = notice.begin_check().unwrap();
        notice.reset();
        notice.reset();
        notice.checked(invalidated, Ok([0, 0]));
        let report = notice.report(false);
        for expected in [
            "kind=reconcile",
            "requested=4",
            "succeeded=1",
            "failed=1",
            "cancelled=1",
            "invalidated=1",
            "discarded=2",
            "active=false",
        ] {
            assert!(report.contains(expected), "{report}");
        }
        for secret in ["private", "secret", "ARW", "xmp>", "123456789", "987654321"] {
            assert!(!report.contains(secret));
        }
        assert!(notice.metrics.last_elapsed.is_some());
        assert!(notice.metrics.started.is_none());
        assert!(notice.check_error.is_none());
        notice.metrics.discarded = u64::MAX;
        notice.checked(invalidated, Ok([0, 0]));
        assert_eq!(notice.metrics.discarded, u64::MAX);
        assert!(notice.report(true).len() < 512);
    }

    /// 실패/취소/적용/새 검토와 카탈로그 교체 뒤 늦은 응답은 안내를 되돌리지 않는다.
    #[test]
    fn explicit_scope_check_rejects_stale_and_preserves_failure_baseline() {
        let mut notice = RangeNotice {
            token: Some([1, 2]),
            ..Default::default()
        };
        let first = notice.begin_check().unwrap();
        assert!(notice.begin_check().is_none());
        notice.checked(first, Ok([1, 2]));
        assert!(!notice.changed);
        let checked = notice.checked;
        let failed = notice.begin_check().unwrap();
        notice.checked(failed, Err("DB unavailable".into()));
        assert_eq!(notice.checked, checked);
        assert!(notice.check_error.is_some());
        assert_eq!(notice.token, Some([1, 2]));
        let cancelled = notice.begin_check().unwrap();
        notice.invalidate_check();
        let current = notice.begin_check().unwrap();
        notice.checked(cancelled, Ok([9, 9]));
        assert_eq!(notice.checking, Some(current));
        assert!(!notice.changed);
        notice.checked(current, Ok([1, 3]));
        assert!(notice.changed);
        let unchanged = notice.begin_check().unwrap();
        notice.checked(unchanged, Ok([1, 2]));
        assert!(notice.changed);
        let applying = notice.begin_check().unwrap();
        notice.applied();
        notice.checked(applying, Err("late".into()));
        assert!(notice.check_error.is_none());
        let old_catalog = notice.begin_check().unwrap();
        notice = RangeNotice {
            token: Some([1, 2]),
            ..Default::default()
        };
        let new_catalog = notice.begin_check().unwrap();
        assert_ne!(old_catalog, new_catalog);
        notice.checked(old_catalog, Ok([5, 5]));
        assert!(!notice.changed);
        assert!(notice.checked.is_none());
        notice.checked(new_catalog, Ok([1, 2]));
        assert!(notice.checked.is_some());
    }

    /// 후속 범위의 변경 안내는 다음 읽기에도 유지하고 첫 재탐색·선택 범위에서만 초기화한다.
    #[test]
    fn range_notice_survives_later_batches_and_application() {
        let mut notice = RangeNotice::default();
        let mut page = photo_catalog::XmpReviewPage {
            change_token: [1, 1],
            after: None,
            next: None,
            total: 3,
            remaining: 2,
            limit: 1,
        };
        notice.inventoried(Some(&page));
        assert!(!notice.changed);
        page.after = Some(photo_catalog::PhotoId::parse(&"1".repeat(32)).unwrap());
        notice.inventoried(Some(&page));
        assert!(!notice.changed);
        page.change_token[0] += 1;
        notice.inventoried(Some(&page));
        assert!(notice.changed);
        notice.inventoried(Some(&page));
        assert!(notice.changed);
        page.after = None;
        notice.inventoried(Some(&page));
        assert!(!notice.changed);
        notice.applied();
        assert!(notice.changed);
        notice.inventoried(None);
        notice.applied();
        assert!(!notice.changed);
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    /// 실제 입력으로 필터·페이지·탐색 컨트롤과 행 표시를 함께 그린다.
    fn frame(
        ctx: &egui::Context,
        view: &mut View,
        key: Option<egui::Key>,
        query_focus: bool,
    ) -> Vec<usize> {
        let events = key
            .map(|key| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut visible = Vec::new();
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.controls(ui);
                    if query_focus {
                        ui.memory_mut(|m| m.request_focus(ui.make_persistent_id("review-search")));
                    }
                    let paths: Vec<_> = (0..205)
                        .map(|i| std::path::PathBuf::from(format!("사진_{i:03}.ARW")))
                        .collect();
                    let indices = view.matching(
                        paths
                            .iter()
                            .enumerate()
                            .map(|(i, p)| (i, p.as_path(), false, false)),
                    );
                    visible = view.page(ui, &indices, true).to_vec();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for &index in &visible {
                            view.row(ui, index, format!("사진 {index}"));
                        }
                    });
                });
            },
        );
        visible
    }

    /// 현재 행은 페이지 경계를 넘어 노출되며 Space는 반영이 아닌 행 선택 의도만 만든다.
    #[test]
    fn review_keyboard_crosses_pages_and_preserves_search() {
        let ctx = egui::Context::default();
        let mut view = View::default();
        view.focus_rows();
        frame(&ctx, &mut view, None, false);
        frame(&ctx, &mut view, None, false);
        let visible = frame(&ctx, &mut view, Some(egui::Key::PageDown), false);
        assert_eq!(view.current, Some(100));
        assert_eq!(visible, (100..200).collect::<Vec<_>>());
        frame(&ctx, &mut view, Some(egui::Key::End), false);
        assert_eq!(view.current, Some(204));
        frame(&ctx, &mut view, Some(egui::Key::Space), false);
        assert_eq!(view.take_command(), Some((204, egui::Key::Space)));
        frame(&ctx, &mut view, None, true);
        frame(&ctx, &mut view, Some(egui::Key::Space), false);
        assert!(view.take_command().is_none());
        view.query = "사진_001".into();
        frame(&ctx, &mut view, None, false);
        assert_eq!(view.current, Some(1));
        assert_eq!(view.page, 0);
        view.focus_rows();
        frame(&ctx, &mut view, None, false);
        assert_eq!(view.query, "사진_001");
        view.query = "missing".into();
        assert!(frame(&ctx, &mut view, None, false).is_empty());
        assert_eq!(view.current, None);
    }
    /// 새 모달의 크기 계산 첫 프레임에도 배경 검토의 선택 키가 새지 않는다.
    #[test]
    fn opening_overlay_blocks_background_review_keys_immediately() {
        for commands in [false, true] {
            let ctx = egui::Context::default();
            let mut view = View::default();
            view.focus_rows();
            frame(&ctx, &mut view, None, false);
            frame(&ctx, &mut view, None, false);
            if commands {
                crate::command_palette::open(&ctx);
            } else {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("keyboard-help"), true));
            }
            frame(&ctx, &mut view, Some(egui::Key::Space), false);
            assert!(view.take_command().is_none());
            frame(&ctx, &mut view, Some(egui::Key::End), false);
            assert_eq!(view.current, Some(0));
        }
    }
    /// 선택만 필터에서 현재 행이 빠지면 현재 위치와 표시 페이지가 함께 유효 범위로 이동한다.
    #[test]
    fn filtered_current_disappearing_resets_visible_page() {
        let paths: Vec<_> = (0..205)
            .map(|i| std::path::PathBuf::from(format!("{i}.ARW")))
            .collect();
        let mut view = View {
            selected_only: true,
            ..Default::default()
        };
        view.matching(
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.as_path(), false, true)),
        );
        view.current = Some(204);
        view.page = 2;
        let rows = view.matching(
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.as_path(), false, i != 204)),
        );
        assert_eq!(view.current, Some(0));
        assert_eq!(view.range(rows.len()), 0..100);
        assert!(view.reveal);
    }
}
