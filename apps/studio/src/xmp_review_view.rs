//! XMP 원문을 복제하지 않고 표시 행만 제한하는 두 검토 창의 공통 탐색 상태.

const PAGE_SIZE: usize = 100;

/// 검색과 필터는 표시만 바꾸며 사진별 적용 선택에는 영향을 주지 않는다.
#[derive(Default)]
pub struct View {
    query: String,
    problems_only: bool,
    selected_only: bool,
    page: usize,
}

impl View {
    /// 검색·필터 변경 시 첫 페이지로 돌아가 표시 범위를 예측 가능하게 유지한다.
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("사진 검색");
            let mut changed = ui
                .add(egui::TextEdit::singleline(&mut self.query).desired_width(160.0))
                .changed();
            changed |= ui.checkbox(&mut self.problems_only, "문제만").changed();
            changed |= ui.checkbox(&mut self.selected_only, "선택만").changed();
            if changed {
                self.page = 0;
            }
        });
    }

    /// 경로·문제·선택의 교집합으로 원래 행 인덱스를 수집한다.
    pub fn matching<'a>(
        &self,
        rows: impl Iterator<Item = (usize, &'a std::path::Path, bool, bool)>,
    ) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        rows.filter_map(|(index, path, problem, selected)| {
            ((!self.problems_only || problem)
                && (!self.selected_only || selected)
                && (query.is_empty() || path.to_string_lossy().to_lowercase().contains(&query)))
            .then_some(index)
        })
        .collect()
    }

    /// 필터 결과가 줄어도 페이지를 유효 범위로 제한하고 최대 100행만 반환한다.
    fn range(&mut self, count: usize) -> std::ops::Range<usize> {
        self.page = self.page.min(count.saturating_sub(1) / PAGE_SIZE);
        let start = self.page * PAGE_SIZE;
        start..(start + PAGE_SIZE).min(count)
    }

    /// 페이지 이동 버튼은 행 스크롤 밖에 두고 필터 밖 선택이 유지됨을 알린다.
    pub fn page<'a>(&mut self, ui: &mut egui::Ui, indices: &'a [usize]) -> &'a [usize] {
        self.range(indices.len());
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("이전 100장"))
                .clicked()
            {
                self.page -= 1;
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
            }
        });
        ui.weak("검색·페이지 밖 선택도 적용 대상에 포함됩니다.");
        &indices[self.range(indices.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(view.matching(rows()), vec![0, 1, 2]);
        view.problems_only = true;
        assert_eq!(view.matching(rows()), vec![0, 2]);
        view.selected_only = true;
        assert_eq!(view.matching(rows()), vec![0]);
    }
}
