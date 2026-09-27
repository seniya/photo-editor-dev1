//! 적용된 검색 조건을 표시하고 범위·정렬을 유지한 채 하나씩 해제한다.
use photo_catalog::Filter;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Text,
    Rating,
    Flag,
    Date,
    Iso,
    Lens,
    Label,
}

/// 적용된 조건만 모으며 입력 중인 폼이나 정렬·소스는 필터 칩으로 해제하지 않는다.
fn chips(filter: &Filter) -> Vec<(Field, String)> {
    let mut rows = Vec::new();
    if !filter.text.is_empty() {
        rows.push((Field::Text, format!("검색: {}", filter.text)));
    }
    if filter.rating_min > 0 {
        rows.push((Field::Rating, format!("★ {} 이상", filter.rating_min)));
    }
    if let Some(flag) = filter.flag {
        rows.push((
            Field::Flag,
            match flag {
                1 => "채택",
                -1 => "거부",
                _ => "미지정",
            }
            .into(),
        ));
    }
    if !filter.date_from.is_empty() || !filter.date_to.is_empty() {
        rows.push((
            Field::Date,
            format!("날짜: {} ~ {}", filter.date_from, filter.date_to),
        ));
    }
    if filter.iso_min > 0 || filter.iso_max > 0 {
        rows.push((
            Field::Iso,
            format!(
                "ISO: {} ~ {}",
                filter.iso_min,
                if filter.iso_max == 0 {
                    "제한 없음".into()
                } else {
                    filter.iso_max.to_string()
                }
            ),
        ));
    }
    if !filter.lens.is_empty() {
        rows.push((Field::Lens, format!("렌즈: {}", filter.lens)));
    }
    if let Some(label) = &filter.label {
        rows.push((Field::Label, format!("라벨: {label}")));
    }
    rows
}

/// 하나의 검색 조건만 해제하고 나머지 조건 및 사진 범위를 보존한다.
fn without(filter: &Filter, field: Field) -> Filter {
    let mut next = filter.clone();
    match field {
        Field::Text => next.text.clear(),
        Field::Rating => next.rating_min = 0,
        Field::Flag => next.flag = None,
        Field::Date => {
            next.date_from.clear();
            next.date_to.clear();
        }
        Field::Iso => {
            next.iso_min = 0;
            next.iso_max = 0;
        }
        Field::Lens => next.lens.clear(),
        Field::Label => next.label = None,
    }
    next
}

/// 적용된 조건 칩을 눌렀을 때만 새 질의를 반환하며 사진·체크 집합은 직접 수정하지 않는다.
pub fn active(ui: &mut egui::Ui, filter: &Filter, enabled: bool) -> Option<Filter> {
    let rows = chips(filter);
    let mut result = None;
    if !rows.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.small("적용 중");
            for (field, label) in rows {
                let short: String = label.chars().take(24).collect();
                let suffix = if short.chars().count() < label.chars().count() {
                    "…"
                } else {
                    ""
                };
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(format!("{short}{suffix} ×")).small(),
                    )
                    .on_hover_text(format!(
                        "{label}\n이 조건만 해제합니다. 입력 중인 다른 변경은 적용하지 않습니다."
                    ))
                    .clicked()
                {
                    result = Some(without(filter, field));
                }
            }
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 필터 칩 해제는 다른 조건·범위·정렬에 영향을 주지 않는다.
    #[test]
    fn clear_one_preserves_scope_sort_and_other_filters() {
        let filter = Filter {
            text: "사진".into(),
            rating_min: 4,
            flag: Some(1),
            date_from: "2026-01-01".into(),
            iso_min: 200,
            lens: "35mm".into(),
            label: Some("검토".into()),
            source: photo_catalog::Source::Collection(42),
            descending: true,
            ..Default::default()
        };
        assert_eq!(chips(&filter).len(), 7);
        for (field, _) in chips(&filter) {
            let next = without(&filter, field);
            assert_eq!(next.source, filter.source);
            assert_eq!(next.sort, filter.sort);
            assert_eq!(next.descending, filter.descending);
            assert_eq!(
                chips(&next),
                chips(&filter)
                    .into_iter()
                    .filter(|(f, _)| *f != field)
                    .collect::<Vec<_>>()
            );
        }
    }
}
