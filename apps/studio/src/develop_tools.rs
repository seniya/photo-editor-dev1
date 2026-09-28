//! 현상 보정의 탐색·접기·직접 도구 진입. 편집값은 소유하지 않는다.
use egui::{Context, Id};
use photo_core::edit::EditSpec;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Basic,
    Wb,
    Denoise,
    Sharpen,
    Lens,
    Range,
    Color,
    Hsl,
    Effects,
    Transform,
    Spots,
}
impl Group {
    /// 기존 탭과 검색어를 같은 보정 그룹에 연결한다.
    fn terms(self) -> &'static str {
        match self {
            Self::Basic => {
                "기본 basic 프로필 profile 카메라 색감 노출 exposure 대비 contrast 밝은 영역 highlights 어두운 영역 shadows"
            }
            Self::Wb => "기본 화이트밸런스 WB 색온도 색조 temp tint",
            Self::Denoise => "디테일 detail 노이즈 감소 noise reduction",
            Self::Sharpen => "디테일 detail 선명하게 하기 sharpening",
            Self::Lens => "렌즈 교정 lens corrections 왜곡 비네팅",
            Self::Range => "톤 범위 고급 블랙 화이트 포인트 하이라이트 여유 levels",
            Self::Color => {
                "톤 곡선 tone curve 파라메트릭 parametric 자유 곡선 RGB 색 보정 color grading"
            }
            Self::Hsl => "색상 믹서 color mixer HSL 색조 채도 광도",
            Self::Effects => "효과 effects 비네팅 vignette 그레인 grain 자르기 후",
            Self::Spots => "점 제거 spot removal 힐링 heal 복제 clone 먼지",
            Self::Transform => "변형 transform upright 원근 perspective 수직 수평 가로세로비 배율",
        }
    }

    /// 저장된 설정의 변경 여부를 판단한다. 비활성 상태에 남은 값도 숨기지 않는다.
    pub fn changed(self, spec: &EditSpec) -> bool {
        let neutral = EditSpec::neutral();
        match self {
            Self::Basic => {
                spec.exposure_ev() != neutral.exposure_ev()
                    || spec.contrast() != neutral.contrast()
                    || spec.shadows() != 0.0
                    || spec.highlights() != 0.0
                    || spec.camera_look() != neutral.camera_look()
                    || !spec.basic().is_identity()
            }
            Self::Wb => spec.adjustments()[..2] != neutral.adjustments()[..2],
            Self::Denoise => spec.denoise() != neutral.denoise(),
            Self::Sharpen => spec.sharpen() != neutral.sharpen(),
            Self::Lens => spec.lens() != neutral.lens(),
            Self::Range => {
                spec.black_point() != neutral.black_point()
                    || spec.white_point() != neutral.white_point()
                    || spec.highlight_headroom() != neutral.highlight_headroom()
            }
            Self::Color => {
                spec.color_edit() != neutral.color_edit()
                    || spec.extension().values()[6..13] != [0.0; 7]
            }
            Self::Hsl => spec.hsl() != neutral.hsl() || spec.extension().has_hsl(),
            Self::Transform => spec.extension().has_transform(),
            Self::Spots => !spec.spots().is_empty(),
            Self::Effects => photo_core::basic::Effect::ALL
                .iter()
                .any(|e| spec.basic().effect(*e) != e.range().0),
        }
    }
}

/// 도구 찾기 메뉴의 검색어와 "변경 보정만" 조건.
pub struct Filter {
    query: String,
    changed_only: bool,
}
impl Filter {
    /// 접힌 검색 메뉴에서도 현재 필터를 유지하고 적용 여부를 표시할 수 있게 읽는다.
    pub fn current(ctx: &Context) -> Self {
        ctx.data(|d| Self {
            query: d
                .get_temp::<String>(Id::new("develop-search"))
                .unwrap_or_default(),
            changed_only: d
                .get_temp::<bool>(Id::new("develop-changed-only"))
                .unwrap_or(false),
        })
    }

    /// 숨은 검색 조건이 기본 보정을 가릴 때 메뉴 이름으로 알린다.
    pub fn active(&self) -> bool {
        !self.query.trim().is_empty() || self.changed_only
    }

    /// 검색/변경 보정은 전체 그룹에서 찾고 일반 보기만 현재 탭에 한정한다.
    pub fn shows(&self, group: Group, spec: &EditSpec) -> bool {
        let searching = !self.query.trim().is_empty();
        (!self.changed_only || group.changed(spec))
            && (!searching
                || group
                    .terms()
                    .to_lowercase()
                    .contains(&self.query.trim().to_lowercase()))
    }
}

/// 도구 탐색은 보기 상태만 수정하며 키보드 포커스가 검색에 있을 때 사진 단축키를 막는다.
pub fn search(ui: &mut egui::Ui) -> Filter {
    let mut query = ui.ctx().data(|d| {
        d.get_temp::<String>(Id::new("develop-search"))
            .unwrap_or_default()
    });
    let mut changed_only = ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::new("develop-changed-only"))
            .unwrap_or(false)
    });
    let mut solo = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(Id::new("develop-solo")).unwrap_or(false));
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut query)
                .hint_text("보정 도구 검색")
                .desired_width((ui.available_width() - 76.0).max(100.0)),
        );
        if ui.small_button("지우기").clicked() {
            query.clear();
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut changed_only, "변경 보정만").on_hover_text(
            "초기값에서 바뀐 모든 보정 그룹. 곡선·마스크와 비활성 설정도 포함합니다.",
        );
        ui.checkbox(&mut solo, "하나씩 펼치기");
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(Id::new("develop-search"), query.clone());
        d.insert_temp(Id::new("develop-changed-only"), changed_only);
        d.insert_temp(Id::new("develop-solo"), solo);
    });
    Filter {
        query,
        changed_only,
    }
}

/// 공통 접기 동작. 검색은 일치한 그룹을 열고 Solo는 마지막으로 누른 그룹 하나만 연다.
pub fn section<R>(
    ui: &mut egui::Ui,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) {
    let scope = ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::new("develop-controls-scope"))
            .unwrap_or(false)
    });
    let solo = scope
        && ui
            .ctx()
            .data(|d| d.get_temp::<bool>(Id::new("develop-solo")).unwrap_or(false));
    let search = if scope {
        ui.ctx().data(|d| {
            d.get_temp::<String>(Id::new("develop-search"))
                .unwrap_or_default()
        })
    } else {
        String::new()
    };
    let direct = scope
        && ui
            .ctx()
            .data(|d| d.get_temp::<usize>(Id::new("direct-tool")))
            .is_some_and(|category| {
                (category == 3 && title == "자르기·수평")
                    || (category == 5 && title == "국소 마스크")
            });
    if direct {
        ui.ctx()
            .data_mut(|d| d.remove::<usize>(Id::new("direct-tool")));
    }
    let active = ui
        .ctx()
        .data(|d| d.get_temp::<String>(Id::new("develop-solo-group")));
    let forced = if direct || !search.trim().is_empty() {
        Some(true)
    } else if solo {
        Some(active.as_deref().map_or(default_open, |v| v == title))
    } else {
        None
    };
    // Solo 첫 표시도 한 그룹만 열도록 첫 기본 펼침 그룹을 즉시 기록한다.
    if solo && active.is_none() && default_open {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("develop-solo-group"), title.to_owned()));
    }
    let response = egui::CollapsingHeader::new(egui::RichText::new(title).strong())
        .default_open(default_open)
        .open(forced)
        .show_unindented(ui, body);
    if solo && search.trim().is_empty() && response.header_response.clicked() {
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                Id::new("develop-solo-group"),
                if forced == Some(true) {
                    String::new()
                } else {
                    title.to_owned()
                },
            )
        });
    }
}

/// 직접 도구 진입 시 검색/접기 상태를 정리하고 사진 위 도구의 입력 소유자를 하나로 만든다.
pub fn open(ctx: &Context, category: usize) {
    ctx.data_mut(|d| {
        d.insert_temp(Id::new("develop-panel-visible"), true);
        d.insert_temp(Id::new("adjustment-category"), category);
        d.insert_temp(Id::new("develop-search"), String::new());
        d.insert_temp(Id::new("develop-changed-only"), false);
        d.insert_temp(
            Id::new("develop-solo-group"),
            if category == 5 {
                "국소 마스크"
            } else {
                "자르기·수평"
            }
            .to_owned(),
        );
        d.insert_temp(Id::new("crop-overlay-enabled"), category == 3);
        d.insert_temp(Id::new("mask-draw"), category == 5);
        d.insert_temp(Id::new("direct-tool"), category);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 도구 찾기와 변경 보정 보기는 모든 보정 그룹에서 찾고 편집 정본은 유지한다.
    #[test]
    fn search_finds_hidden_changes_without_editing() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.0);
        spec.set_wb(0.2, 0.0);
        let before = spec;
        let filter = Filter {
            query: " SHARPENING ".into(),
            changed_only: false,
        };
        assert!(filter.shows(Group::Sharpen, &spec));
        assert!(!filter.shows(Group::Basic, &spec));
        let filter = Filter {
            query: String::new(),
            changed_only: true,
        };
        assert!(filter.shows(Group::Basic, &spec));
        assert!(filter.shows(Group::Wb, &spec));
        assert!(!filter.shows(Group::Sharpen, &spec));
        let filter = Filter {
            query: "밝은 영역".into(),
            changed_only: false,
        };
        assert!(filter.shows(Group::Basic, &spec));
        assert!(!filter.shows(Group::Color, &spec));
        assert_eq!(spec, before);
    }

    /// 실제 헤더 도형을 포인터 대상으로 찾는다.
    fn text_pos(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_pos(s, label)),
            _ => None,
        }
    }

    /// 애니메이션을 제외한 실제 Solo 패널 입력과 펼침 상태를 읽는다.
    fn frame(ctx: &Context, events: Vec<egui::Event>) -> (egui::FullOutput, Vec<&'static str>) {
        let mut shown = Vec::new();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.style_mut(|s| s.animation_time = 0.);
                egui::CentralPanel::default().show(ctx, |ui| {
                    for name in ["기본 보정", "국소 마스크"] {
                        section(ui, name, true, |ui| {
                            shown.push(name);
                            ui.label("보정값");
                        });
                    }
                });
            },
        );
        (output, shown)
    }

    /// Solo는 실제 클릭으로 한 그룹만 열고 검색 해제 뒤에도 선택을 보존한다.
    #[test]
    fn solo_click_search_and_direct_entry_preserve_view_contract() {
        for ppp in [1., 1.5, 2.] {
            let ctx = Context::default();
            ctx.set_pixels_per_point(ppp);
            ctx.data_mut(|d| {
                d.insert_temp(Id::new("develop-controls-scope"), true);
                d.insert_temp(Id::new("develop-solo"), true);
            });
            frame(&ctx, vec![]);
            let (output, shown) = frame(&ctx, vec![]);
            assert_eq!(shown, vec!["기본 보정"]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| text_pos(&s.shape, "국소 마스크"))
                .unwrap();
            for pressed in [true, false] {
                frame(
                    &ctx,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(frame(&ctx, vec![]).1, vec!["국소 마스크"]);
            ctx.data_mut(|d| d.insert_temp(Id::new("develop-search"), "노출".to_owned()));
            assert_eq!(frame(&ctx, vec![]).1.len(), 2);
            open(&ctx, 3);
            assert!(!crate::mask_editor::active(&ctx));
            assert_eq!(
                ctx.data(|d| d.get_temp::<bool>(Id::new("crop-overlay-enabled"))),
                Some(true)
            );
            open(&ctx, 5);
            assert!(crate::mask_editor::active(&ctx));
            assert_eq!(
                ctx.data(|d| d.get_temp::<bool>(Id::new("crop-overlay-enabled"))),
                Some(false)
            );
            assert_eq!(frame(&ctx, vec![]).1, vec!["국소 마스크"]);
            // 정밀 값 창은 현상 패널의 검색/Solo 상태에 종속되지 않는다.
            ctx.data_mut(|d| d.insert_temp(Id::new("develop-controls-scope"), false));
            assert!(!frame(&ctx, vec![]).1.is_empty());
        }
    }
    /// 접힌 마스크를 직접 열 때 애니메이션 첫 프레임에서 그리기 모드를 잃지 않는다.
    #[test]
    fn direct_mask_entry_survives_previously_collapsed_header() {
        let ctx = Context::default();
        let mut spec = EditSpec::neutral();
        let mut masks = spec.masks();
        masks.0[0] = photo_core::masks::Mask::new(1).unwrap();
        spec.set_masks(masks);
        let before = spec;
        ctx.data_mut(|d| {
            d.insert_temp(Id::new("develop-controls-scope"), true);
            d.insert_temp(Id::new("adjustment-category"), 5usize);
        });
        let mut output = mask_frame(&ctx, &mut spec, vec![]);
        for _ in 0..4 {
            output = mask_frame(&ctx, &mut spec, vec![]);
        }
        let pos = output
            .shapes
            .iter()
            .find_map(|s| text_pos(&s.shape, "국소 마스크"))
            .unwrap();
        for pressed in [true, false] {
            mask_frame(
                &ctx,
                &mut spec,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        for _ in 0..8 {
            mask_frame(&ctx, &mut spec, vec![]);
        }
        assert!(!crate::mask_editor::active(&ctx));
        open(&ctx, 5);
        for _ in 0..6 {
            mask_frame(&ctx, &mut spec, vec![]);
            assert!(crate::mask_editor::active(&ctx));
        }
        assert_eq!(spec, before);
    }

    /// 실제 마스크 패널의 기본 애니메이션과 숨김 시 입력 해제를 재현한다.
    fn mask_frame(
        ctx: &Context,
        spec: &mut EditSpec,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.data_mut(|d| d.insert_temp(Id::new("mask-controls-visible"), false));
        let out = ctx.run(
            egui::RawInput {
                time: Some(ctx.cumulative_frame_nr() as f64 / 60.),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::mask_editor::controls(ui, spec, true);
                });
            },
        );
        if !ctx.data(|d| {
            d.get_temp::<bool>(Id::new("mask-controls-visible"))
                .unwrap_or(false)
        }) {
            ctx.data_mut(|d| d.insert_temp(Id::new("mask-draw"), false));
        }
        out
    }
}
