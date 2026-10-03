//! 원본 좌표의 제한 마스크 입력. 사진 위 포인터와 정밀 수치는 같은 명세를 쓴다.
//!
//! 래스터 슬롯(종류4)은 격자를 카탈로그 내용 주소 저장소에 두고 명세에는 주소만 담는다
//! (ADR-0114). 칠하는 동안에는 초안 격자에만 쓰고, 포인터를 놓을 때 격자를 먼저 저장한 뒤
//! 명세의 주소를 바꾼다. Esc는 초안을 버리고 동작 이전 명세로 되돌린다.
use photo_core::{
    edit::EditSpec, geometry::Geometry, lens::LensTransform, masks::Mask, orientation::Orientation,
    raster_mask::RasterMask,
};
use std::sync::{Arc, Mutex};

/// 칠하는 중인 래스터 격자. 포인터를 놓기 전까지 명세·카탈로그에 반영하지 않는다.
/// 화면 미리보기는 [`paint_draft`]로 이 격자를 받아 GPU에 올린다(저장·출력은 무시).
struct Draft {
    photo: String,
    slot: usize,
    /// 칠하기 시작할 때 슬롯이 참조하던 주소.
    base: photo_core::masks::RasterId,
    /// 마지막 획의 세대(0이 아님).
    generation: u64,
    grid: Arc<RasterMask>,
}

/// 초안 세대 발급기. 프로세스 전체에서 단조 증가하므로 사진·슬롯이 바뀌어도 겹치지 않는다.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 다음 초안 세대.
fn next_generation() -> u64 {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// 현재 사진의 칠하는 중인 초안을 화면 미리보기용으로 돌려준다.
pub fn paint_draft(photo_id: &str) -> Option<crate::mask_grids::PaintDraft> {
    draft_lock()
        .as_ref()
        .filter(|d| d.photo == photo_id)
        .map(|d| crate::mask_grids::PaintDraft {
            slot: d.slot,
            base: d.base,
            generation: d.generation,
            grid: d.grid.clone(),
        })
}

/// 초안이 바뀌어(칠함·버림·확정) 화면을 다시 그려야 하는지 한 번 읽고 지운다.
pub fn take_draft_changed(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("mask-draft-changed")))
        .unwrap_or(false)
}

/// 초안 변경을 알린다.
fn mark_draft_changed(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draft-changed"), true));
}

/// 한 창에 포인터가 하나이므로 초안도 하나다. 테스트 빌드는 병렬 테스트끼리 섞이지 않도록
/// 스레드마다 따로 둔다.
fn draft() -> &'static Mutex<Option<Draft>> {
    #[cfg(test)]
    {
        thread_local! {
            static LOCAL: &'static Mutex<Option<Draft>> = Box::leak(Box::new(Mutex::new(None)));
        }
        LOCAL.with(|d| *d)
    }
    #[cfg(not(test))]
    {
        static DRAFT: Mutex<Option<Draft>> = Mutex::new(None);
        &DRAFT
    }
}

/// 초안 잠금. 중독은 초안을 버려 이전 명세를 유지한다.
fn draft_lock() -> std::sync::MutexGuard<'static, Option<Draft>> {
    draft().lock().unwrap_or_else(|e| {
        let mut guard = e.into_inner();
        *guard = None;
        guard
    })
}

/// 현재 사진의 활성 센서 크기를 기록한다. 새 래스터 격자 크기를 정하는 데 쓴다.
pub fn set_sensor_size(ctx: &egui::Context, size: (u32, u32)) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-sensor-size"), size));
}

/// 기록된 활성 센서 크기.
fn sensor_size(ctx: &egui::Context) -> Option<(u32, u32)> {
    ctx.data(|d| d.get_temp::<(u32, u32)>(egui::Id::new("mask-sensor-size")))
}

/// 래스터 슬롯의 격자를 등록부/카탈로그에서 찾는다. 없으면 `None`.
fn slot_grid(spec: &EditSpec, slot: usize) -> Option<Arc<RasterMask>> {
    spec.masks().0[slot].raster_id()?;
    let mut single = *spec;
    let mut masks = photo_core::masks::Masks::default();
    masks.0[slot] = spec.masks().0[slot];
    single.set_masks(masks);
    crate::mask_grids::resolve(&single)
        .ok()
        .and_then(|(grids, _)| grids[slot].clone())
}

/// 격자를 저장하고 슬롯을 그 격자를 참조하도록 바꾼다. 실패하면 슬롯을 그대로 둔다.
fn store_slot(
    masks: &mut photo_core::masks::Masks,
    slot: usize,
    mask: Mask,
    grid: RasterMask,
) -> Result<(), String> {
    let id = crate::mask_grids::store(grid)?;
    masks.0[slot] = mask.to_raster(id);
    Ok(())
}

/// 세션 내 선택 도구를 반환한다. 작업 공간에 영속화하지 않는다.
pub fn active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("mask-draw")))
        .unwrap_or(false)
}

/// 도구를 떠날 때 미완료 획을 취소한다. 다른 사진의 명세에는 이전 획을 복원하지 않는다.
pub fn leave(ctx: &egui::Context, spec: &mut EditSpec, photo_id: Option<&str>) -> bool {
    let before = *spec;
    let same_photo = ctx
        .data(|d| d.get_temp::<String>(egui::Id::new("mask-photo")))
        .as_deref()
        == photo_id;
    if let Some((base, _)) = ctx.data_mut(|d| {
        d.remove_temp::<(photo_core::masks::Masks, [f32; 2])>(egui::Id::new("mask-stroke"))
    }) && same_photo
    {
        spec.set_masks(base);
    }
    if draft_lock().take().is_some() {
        mark_draft_changed(ctx);
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
    before != *spec
}

/// 고른 마스크 번호(0~7). 4 이상이면 두 번째 묶음(5~8)이다.
fn selected_mask(ctx: &egui::Context) -> usize {
    ctx.data(|d| d.get_temp::<usize>(egui::Id::new("mask-selected")))
        .unwrap_or(0)
        .min(7)
}

/// 최대 8슬롯의 설정/해제·좌표·강도·보정값을 편집한다. 5~8을 고르면 두 번째 묶음을 첫 자리로
/// 바꿔 끼운 뒤 같은 편집 코드를 쓰고 되돌린다(G2).
pub fn controls(ui: &mut egui::Ui, spec: &mut EditSpec, allow_draw: bool) -> bool {
    let bank = selected_mask(ui.ctx()) / 4;
    let other = if bank == 0 {
        spec.extra_masks()
    } else {
        spec.masks()
    };
    if bank == 1 {
        spec.swap_mask_bank();
    }
    let changed = controls_bank(ui, spec, allow_draw, other, bank);
    if bank == 1 {
        spec.swap_mask_bank();
    }
    changed
}

/// 묶음 하나(첫 자리에 끼운 묶음)를 편집한다. `other`는 다른 묶음(이름 표시용)이다.
fn controls_bank(
    ui: &mut egui::Ui,
    spec: &mut EditSpec,
    allow_draw: bool,
    other: photo_core::masks::Masks,
    bank: usize,
) -> bool {
    let before = spec.masks();
    let mut masks = before;
    let locals_before = spec.mask_locals();
    let mut locals = locals_before;
    crate::develop_tools::section(
        ui,
        "국소 마스크",
        allow_draw
            && ui
                .ctx()
                .data(|d| d.get_temp::<usize>(egui::Id::new("adjustment-category")))
                == Some(5),
        |ui| {
            if allow_draw {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("mask-controls-visible"), true));
            }
            let mut full = selected_mask(ui.ctx());
            // 쓰는 마스크와 지금 고른 칸만 보인다. 빈 칸은 `＋ 새 마스크`가 다음 빈 칸을 고른다.
            let kinds: [f32; 8] = std::array::from_fn(|i| {
                if i / 4 == bank {
                    masks.0[i % 4]
                } else {
                    other.0[i % 4]
                }
                .values()[0]
            });
            if kinds.iter().all(|k| *k == 0.) {
                crate::theme::caption(
                    ui,
                    "새 마스크의 종류를 고른 뒤 사진 위에서 위치와 범위를 지정합니다.",
                );
            }
            // 마스크 목록: Lightroom처럼 한 줄에 하나, 오른쪽에 꺼짐 상태를 흐리게 보인다.
            {
                for i in 0..8 {
                    let values = if i / 4 == bank {
                        masks.0[i % 4]
                    } else {
                        other.0[i % 4]
                    }
                    .values();
                    if values[0] == 0. && i != full {
                        continue;
                    }
                    let name = match values[0] as u32 {
                        1 => "선형",
                        2 => "방사형",
                        3 => "선분",
                        4 => "칠하기",
                        _ => "새 마스크",
                    };
                    let state = if values[0] != 0. && values[1] == 0. {
                        "꺼짐"
                    } else {
                        ""
                    };
                    if crate::theme::list_row(ui, full == i, &format!("{} {name}", i + 1), state)
                        .clicked()
                    {
                        full = i;
                    }
                }
                let next = (0..8).find(|i| kinds[*i] == 0. && *i != full);
                if kinds[full] != 0.
                    && let Some(next) = next
                    && crate::theme::button(ui, "＋ 새 마스크")
                        .on_hover_text("최대 8개 · 5~8번은 칠하기 격자를 쓸 수 없습니다")
                        .clicked()
                {
                    full = next;
                }
            }
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("mask-selected"), full));
            // 다른 묶음을 골랐으면 이번 화면에서는 편집하지 않는다(다음 화면에서 그 묶음을 끼운다).
            if full / 4 != bank {
                return;
            }
            let selected = full % 4;
            let size = sensor_size(ui.ctx()).filter(|_| allow_draw);
            let mut error = None;
            crate::theme::group_label(ui, "종류");
            // 종류 단추를 같은 폭 한 줄로 둔다(칠하기는 1~4번에서만).
            let paint = size.filter(|_| bank == 0);
            crate::theme::fill_row(ui, if paint.is_some() { 4 } else { 3 }, |ui, width| {
                for (kind, name) in [(1, "선형"), (2, "방사형"), (3, "선분 브러시")] {
                    if crate::theme::button_kind(
                        ui,
                        crate::theme::Kind::Secondary,
                        name,
                        true,
                        width,
                    )
                    .clicked()
                    {
                        masks.0[selected] = Mask::new(kind).unwrap();
                    }
                }
                if let Some(size) = paint
                    && crate::theme::button_kind(
                        ui,
                        crate::theme::Kind::Secondary,
                        "칠하기",
                        true,
                        width,
                    )
                    .on_hover_text("선분 상한 없이 칠하는 격자 마스크")
                    .clicked()
                {
                    let (w, h) = crate::mask_grids::grid_size(size);
                    let grid = RasterMask::empty(w, h).expect("격자 크기 상한 안");
                    if let Err(e) = store_slot(&mut masks, selected, Mask::new(3).unwrap(), grid) {
                        error = Some(e);
                    }
                }
            });
            if masks.0[selected].values()[0] != 0.
                && crate::theme::danger(ui, "이 마스크 삭제", true).clicked()
            {
                masks.0[selected] = Mask::default();
                locals.clear(selected);
            }
            let mut v = masks.0[selected].values();
            let raster = v[0] == photo_core::masks::RASTER_KIND as f32;
            if v[0] != 0. {
                let mut enabled = v[1] != 0.;
                let mut invert = v[2] != 0.;
                crate::theme::fill_row(ui, 2, |ui, width| {
                    if crate::theme::toggle_button(ui, "활성", enabled, false, width).clicked() {
                        enabled = !enabled;
                    }
                    if crate::theme::toggle_button(ui, "반전", invert, false, width).clicked() {
                        invert = !invert;
                    }
                });
                v[1] = u32::from(enabled) as f32;
                v[2] = u32::from(invert) as f32;
                crate::theme::adjustment(ui, "강도", &mut v[3], 0.0..=1.0, 1.);
                if !raster {
                    crate::theme::adjustment(ui, "페더", &mut v[8], 0.0..=1.0, 0.5);
                    ui.collapsing("정밀 좌표", |ui| {
                        crate::theme::caption(ui, "원본 센서 정규화 좌표 (0~1)");
                        for (i, label) in [(4, "시작 X"), (5, "시작 Y"), (6, "끝 X"), (7, "끝 Y")]
                        {
                            crate::theme::adjustment(ui, label, &mut v[i], 0.0..=1.0, 0.5);
                        }
                    });
                }
                for (i, label) in [(9, "노출 EV"), (10, "빨강 EV"), (11, "파랑 EV")] {
                    let bound = if i == 9 { 5. } else { 2. };
                    crate::theme::adjustment(ui, label, &mut v[i], -bound..=bound, 0.);
                }
                // 범위 마스크(E6): 휘도·색 범위로 이 마스크를 좁힌다(교차).
                ui.collapsing("범위 마스크", |ui| {
                    use photo_core::mask_locals::Range;
                    let mut range = locals.range(selected);
                    let before = range;
                    crate::theme::choice_grid(
                        ui,
                        &mut range.kind,
                        &[
                            (Range::None, "없음"),
                            (Range::Luminance, "휘도"),
                            (Range::Color, "색"),
                        ],
                        3,
                    );
                    match range.kind {
                        Range::Luminance => {
                            crate::theme::adjustment(ui, "아래", &mut range.low, 0.0..=1.0, 0.0);
                            crate::theme::adjustment(ui, "위", &mut range.high, 0.0..=1.0, 1.0);
                            crate::theme::adjustment(
                                ui,
                                "매끄러움",
                                &mut range.smoothness,
                                0.0..=1.0,
                                0.5,
                            );
                        }
                        Range::Color => {
                            let mut degrees = range.hue * 360.0;
                            if crate::theme::adjustment(ui, "색상°", &mut degrees, 0.0..=359.0, 0.0)
                            {
                                range.hue = degrees / 360.0;
                            }
                            crate::theme::adjustment(ui, "양", &mut range.amount, 0.0..=1.0, 0.5);
                            if ui
                                .button("사진에서 색 고르기")
                                .on_hover_text("사진을 눌러 그 색을 범위로 고릅니다 · Esc 취소")
                                .clicked()
                            {
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp::<Option<usize>>(
                                        egui::Id::new("range-pick"),
                                        Some(selected),
                                    )
                                });
                            }
                        }
                        Range::None => {}
                    }
                    if range != before {
                        locals.set_range(selected, range);
                    }
                });
                // 로컬 Basic 세트(E5): 전역 Basic과 같은 이름·척도(−100~+100)다.
                ui.collapsing("로컬 보정 · Basic", |ui| {
                    for local in photo_core::mask_locals::Local::ALL {
                        let mut value = locals.get(selected, local);
                        if crate::theme::scaled(
                            ui,
                            local.label(),
                            &mut value,
                            -1.0..=1.0,
                            0.0,
                            crate::theme::Scale::Percent,
                        ) {
                            locals.set(selected, local, value);
                        }
                    }
                });
                if let Some(mask) = Mask::from_values(&v) {
                    masks.0[selected] = mask;
                } else {
                    crate::theme::error_text(ui, "시작과 끝을 다르게 지정하세요.");
                }
                if raster {
                    // 화면 갱신마다 카탈로그를 열지 않도록 등록부만 본다. 화면 현상이 격자를 찾으면
                    // 등록부에 올라온다.
                    let grid = masks.0[selected]
                        .raster_id()
                        .and_then(|id| crate::mask_grids::cached(&id));
                    match grid {
                        Some(grid) => {
                            crate::theme::caption(
                                ui,
                                format!("격자 {}×{}", grid.width(), grid.height()),
                            );
                            if ui.button("격자 비우기").clicked() {
                                let empty = RasterMask::empty(grid.width(), grid.height())
                                    .expect("기존 격자 크기");
                                let mask = masks.0[selected];
                                if let Err(e) = store_slot(&mut masks, selected, mask, empty) {
                                    error = Some(e);
                                }
                            }
                        }
                        None => {
                            ui.colored_label(
                            crate::theme::ERROR,
                            "격자를 찾을 수 없습니다. 화면에는 적용되지 않고 출력은 거부됩니다.",
                        );
                        }
                    }
                }
                if v[0] == 3. {
                    ui.label(format!("사용 선분 {}/16", v[12]));
                    if ui.button("브러시 지우기").clicked() {
                        v[12] = 0.;
                        v[16..].fill(0.);
                        masks.0[selected] = Mask::from_values(&v).unwrap();
                    }
                    if let Some(size) = size.filter(|_| bank == 0)
                        && ui
                            .button("칠하기로 변환")
                            .on_hover_text("현재 브러시를 격자로 옮겨 선분 상한 없이 이어 칠합니다")
                            .clicked()
                    {
                        let (w, h) = crate::mask_grids::grid_size(size);
                        let mask = masks.0[selected];
                        if let Some(grid) = mask.coverage_grid(w, h)
                            && let Err(e) = store_slot(&mut masks, selected, mask, grid)
                        {
                            error = Some(e);
                        }
                    }
                }
                if v[0] == 3. || raster {
                    let mut settings = ui
                        .ctx()
                        .data(|d| d.get_temp::<[f32; 3]>(egui::Id::new("mask-brush")))
                        .unwrap_or([0.05, 0.5, 1.]);
                    crate::theme::adjustment(ui, "크기", &mut settings[0], 0.001..=0.5, 0.05);
                    crate::theme::adjustment(ui, "경도", &mut settings[1], 0.0..=1.0, 0.5);
                    crate::theme::adjustment(ui, "불투명도", &mut settings[2], 0.0..=1.0, 1.);
                    let mut erase = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(egui::Id::new("mask-erase")))
                        .unwrap_or(false);
                    ui.checkbox(&mut erase, "지우개");
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("mask-brush"), settings);
                        d.insert_temp(egui::Id::new("mask-erase"), erase);
                    });
                }
                let canvas_error = ui
                    .ctx()
                    .data_mut(|d| d.remove_temp::<String>(egui::Id::new("mask-canvas-error")));
                if let Some(e) = error.as_ref().or(canvas_error.as_ref()) {
                    crate::theme::error_text(ui, e);
                }
                if allow_draw {
                    let mut drawing = active(ui.ctx());
                    ui.checkbox(&mut drawing, "사진 위에서 그리기 · Esc 취소");
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), drawing));
                }
            }
        },
    );
    spec.set_masks(masks);
    spec.set_mask_locals(locals);
    before != masks || locals_before != locals
}

/// 표시 좌표를 자르기/수평→렌즈→EXIF 역변환해 정규 센서 좌표로 옮긴다.
pub fn source_point(
    p: [f32; 2],
    size: (u32, u32),
    orientation: Orientation,
    spec: &EditSpec,
) -> Option<[f32; 2]> {
    let oriented = orientation.output_size(size.0, size.1);
    let p = Geometry::new(oriented.0, oriented.1, spec).inverse(p);
    let mut p = LensTransform::new(oriented.0, oriented.1, spec.lens())?.source_coordinates(p)?;
    if orientation.swap_xy {
        p.swap(0, 1);
    }
    if orientation.flip_x {
        p[0] = 1. - p[0];
    }
    if orientation.flip_y {
        p[1] = 1. - p[1];
    }
    Some(p)
}

/// 캔버스를 표시하며 포인터 한 동작을 저장 명세로 만들고 Esc는 동작 이전 값으로 되돌린다.
pub fn canvas(
    ctx: &egui::Context,
    view: &crate::view::ViewState,
    spec: &mut EditSpec,
    size: (u32, u32),
    orientation: Orientation,
    photo_id: &str,
) -> bool {
    // 5~8번은 두 번째 묶음을 첫 자리로 바꿔 끼워 같은 그리기 코드를 쓴다(G2).
    let bank = selected_mask(ctx) / 4;
    if bank == 1 {
        spec.swap_mask_bank();
    }
    let changed = canvas_bank(ctx, view, spec, size, orientation, photo_id);
    if bank == 1 {
        spec.swap_mask_bank();
    }
    changed
}

/// 첫 자리에 끼운 묶음의 사진 위 그리기.
fn canvas_bank(
    ctx: &egui::Context,
    view: &crate::view::ViewState,
    spec: &mut EditSpec,
    size: (u32, u32),
    orientation: Orientation,
    photo_id: &str,
) -> bool {
    let before = spec.masks();
    let identity = egui::Id::new("mask-photo");
    let previous_photo = ctx.data(|d| d.get_temp::<String>(identity));
    let changed_photo = previous_photo.as_deref().is_some_and(|old| old != photo_id);
    if previous_photo.as_deref() != Some(photo_id) {
        if draft_lock().take().is_some() {
            mark_draft_changed(ctx);
        }
        ctx.data_mut(|d| {
            d.remove::<(photo_core::masks::Masks, [f32; 2])>(egui::Id::new("mask-stroke"));
            d.insert_temp(identity, photo_id.to_string());
            if changed_photo {
                d.insert_temp(egui::Id::new("mask-draw"), false);
            }
        });
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("photo-canvas"), area));
            let oriented = orientation.output_size(size.0, size.1);
            let dims = Geometry::new(oriented.0, oriented.1, spec).output_size();
            let ppp = ctx.pixels_per_point();
            let physical = egui::Rect::from_min_max(area.min * ppp, area.max * ppp);
            let r = view.rect(physical, dims, ppp);
            let rect = egui::Rect::from_min_max(r.min / ppp, r.max / ppp);
            let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
            if changed_photo {
                return;
            }
            let slot = selected_mask(ctx) % 4;
            let stroke_id = egui::Id::new("mask-stroke");
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if let Some((base, _)) = ctx
                    .data_mut(|d| d.remove_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id))
                {
                    spec.set_masks(base);
                }
                if draft_lock().take().is_some() {
                    mark_draft_changed(ctx);
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
                return;
            }
            if let Some(pos) = response
                .interact_pointer_pos()
                .filter(|p| rect.contains(*p))
            {
                let q = [
                    (pos.x - rect.left()) / rect.width(),
                    (pos.y - rect.top()) / rect.height(),
                ];
                if let Some(p) = source_point(q, size, orientation, spec) {
                    if response.drag_started() || response.clicked() {
                        let start = ctx
                            .input(|i| i.pointer.press_origin())
                            .filter(|pos| rect.contains(*pos))
                            .and_then(|pos| {
                                source_point(
                                    [
                                        (pos.x - rect.left()) / rect.width(),
                                        (pos.y - rect.top()) / rect.height(),
                                    ],
                                    size,
                                    orientation,
                                    spec,
                                )
                            })
                            .unwrap_or(p);
                        ctx.data_mut(|d| d.insert_temp(stroke_id, (spec.masks(), start)));
                    }
                    if response.dragged() || response.clicked() {
                        let (base, last) = ctx
                            .data(|d| d.get_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id))
                            .unwrap_or((spec.masks(), p));
                        let mut masks = spec.masks();
                        let mut v = masks.0[slot].values();
                        if v[0] == 3. {
                            let settings = ctx
                                .data(|d| d.get_temp::<[f32; 3]>(egui::Id::new("mask-brush")))
                                .unwrap_or([0.05, 0.5, 1.]);
                            let erase = ctx
                                .data(|d| d.get_temp::<bool>(egui::Id::new("mask-erase")))
                                .unwrap_or(false);
                            if let Some(mask) = masks.0[slot].stroke([
                                last[0],
                                last[1],
                                p[0],
                                p[1],
                                settings[0],
                                settings[1],
                                settings[2] * if erase { -1. } else { 1. },
                            ]) {
                                masks.0[slot] = mask;
                            } else {
                                ui.painter().text(
                                    area.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "선분 상한입니다. 다른 마스크를 사용하세요.",
                                    egui::FontId::proportional(16.),
                                    crate::theme::ERROR,
                                );
                            }
                        } else if v[0] == photo_core::masks::RASTER_KIND as f32 {
                            let settings = ctx
                                .data(|d| d.get_temp::<[f32; 3]>(egui::Id::new("mask-brush")))
                                .unwrap_or([0.05, 0.5, 1.]);
                            let erase = ctx
                                .data(|d| d.get_temp::<bool>(egui::Id::new("mask-erase")))
                                .unwrap_or(false);
                            let mut guard = draft_lock();
                            if guard
                                .as_ref()
                                .is_none_or(|d| d.photo != photo_id || d.slot != slot)
                            {
                                *guard = slot_grid(spec, slot).and_then(|grid| {
                                    Some(Draft {
                                        photo: photo_id.to_string(),
                                        slot,
                                        base: spec.masks().0[slot].raster_id()?,
                                        generation: next_generation(),
                                        grid: Arc::new((*grid).clone()),
                                    })
                                });
                            }
                            match guard.as_mut() {
                                Some(d) => {
                                    d.generation = next_generation();
                                    mark_draft_changed(ctx);
                                    // 미리보기 작업자가 이전 세대를 들고 있으면 여기서 복사된다.
                                    Arc::make_mut(&mut d.grid).paint_segment([
                                        last[0],
                                        last[1],
                                        p[0],
                                        p[1],
                                        settings[0],
                                        settings[1],
                                        settings[2] * if erase { -1. } else { 1. },
                                    ]);
                                }
                                None => {
                                    ui.painter().text(
                                        area.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "마스크 격자를 찾을 수 없습니다.",
                                        egui::FontId::proportional(16.),
                                        crate::theme::ERROR,
                                    );
                                }
                            }
                        } else if v[0] != 0. {
                            let (_, start) = ctx
                                .data(|d| {
                                    d.get_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id)
                                })
                                .unwrap_or((base, last));
                            v[4..8].copy_from_slice(&[start[0], start[1], p[0], p[1]]);
                            if let Some(mask) = Mask::from_values(&v) {
                                masks.0[slot] = mask;
                            }
                        }
                        spec.set_masks(masks);
                        let continuous =
                            v[0] == 3. || v[0] == photo_core::masks::RASTER_KIND as f32;
                        ctx.data_mut(|d| {
                            d.insert_temp(stroke_id, (base, if continuous { p } else { last }))
                        });
                    }
                }
            }
            // 포인터를 놓으면 초안 격자를 먼저 저장한 뒤 명세의 주소를 바꾼다.
            if response.drag_stopped() || response.clicked() {
                let finished = draft_lock()
                    .take()
                    .filter(|d| d.photo == photo_id && d.slot == slot);
                if let Some(d) = finished {
                    mark_draft_changed(ctx);
                    let mut masks = spec.masks();
                    let mask = masks.0[slot];
                    let grid = Arc::try_unwrap(d.grid).unwrap_or_else(|shared| (*shared).clone());
                    match store_slot(&mut masks, slot, mask, grid) {
                        Ok(()) => spec.set_masks(masks),
                        Err(e) => ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("mask-canvas-error"), e)
                        }),
                    }
                }
            }
            // 동일한 역변환으로 선택 마스크를 화면에 겹친다. 출력 명세에는 오버레이가 없다.
            // 래스터 슬롯은 칠하는 중이면 초안을, 아니면 등록부의 격자를 표본화한다.
            let painter = ui.painter().with_clip_rect(area);
            let guard = draft_lock();
            let cached = spec.masks().0[slot]
                .raster_id()
                .and_then(|id| crate::mask_grids::cached(&id));
            let grid = guard
                .as_ref()
                .filter(|d| d.photo == photo_id && d.slot == slot)
                .map(|d| &*d.grid)
                .or(cached.as_deref());
            for y in 0..24 {
                for x in 0..32 {
                    let q = [(x as f32 + 0.5) / 32., (y as f32 + 0.5) / 24.];
                    if let Some(p) = source_point(q, size, orientation, spec) {
                        let w = spec.masks().0[slot].weight_with(p, grid);
                        if w > 0.01 {
                            let r = egui::Rect::from_min_size(
                                egui::pos2(
                                    rect.left() + x as f32 * rect.width() / 32.,
                                    rect.top() + y as f32 * rect.height() / 24.,
                                ),
                                egui::vec2(rect.width() / 32., rect.height() / 24.),
                            );
                            painter.rect_filled(
                                r,
                                0.,
                                egui::Color32::from_rgba_unmultiplied(255, 50, 50, (w * 70.) as u8),
                            );
                        }
                    }
                }
            }
            drop(guard);
            if response.drag_stopped() || response.clicked() {
                ctx.data_mut(|d| d.remove::<(photo_core::masks::Masks, [f32; 2])>(stroke_id));
            }
        });
    before != spec.masks()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 5~8번을 고르면 두 번째 묶음을 편집한다: 5번에 선형 마스크를 더하면 첫 묶음은 그대로다(G2).
    #[test]
    fn second_bank_slots_edit_extra_masks() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-selected"), 4usize));
        let mut spec = EditSpec::neutral();
        let find = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let run = |events: Vec<egui::Event>, spec: &mut EditSpec| {
            ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("adjustment-category"), 5usize));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        controls(ui, spec, true);
                    });
                },
            )
        };
        run(vec![], &mut spec);
        let out = run(vec![], &mut spec);
        assert!(find(&out, "5 새 마스크").is_some(), "고른 빈 칸만 보인다");
        assert!(
            find(&out, "8 새 마스크").is_none(),
            "고르지 않은 빈 칸은 숨긴다"
        );
        let button = find(&out, "선형").expect("선형 단추");
        let click = [true, false]
            .map(|pressed| egui::Event::PointerButton {
                pos: button,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            })
            .to_vec();
        run(click, &mut spec);
        assert!(spec.masks().is_empty(), "첫 묶음은 그대로");
        assert_eq!(
            spec.extra_masks().0[0].values()[0],
            1.0,
            "5번에 선형 마스크"
        );
        assert!(
            find(&run(vec![], &mut spec), "칠하기").is_none(),
            "두 번째 묶음은 격자 없음"
        );
    }

    /// 사용자 90° 회전 뒤에도 화면 점은 같은 센서 점을 가리킨다(마스크·스포이트 좌표, B8).
    #[test]
    fn source_point_follows_user_rotation() {
        let mut spec = EditSpec::neutral();
        spec.reorient(Orientation::ROTATE_CW);
        let orientation = spec.oriented(Orientation::NORMAL);
        // 시계 방향으로 돌린 화면의 왼쪽 위는 원본의 왼쪽 아래다.
        let p = source_point([0.0, 0.0], (64, 32), orientation, &spec).unwrap();
        assert!(
            (p[0] - 0.0).abs() < 1e-4 && (p[1] - 1.0).abs() < 1e-4,
            "{p:?}"
        );
        let p = source_point([1.0, 0.0], (64, 32), orientation, &spec).unwrap();
        assert!((p[0] - 0.0).abs() < 1e-4 && p[1].abs() < 1e-4, "{p:?}");
    }

    /// 실제 egui 포인터/키 이벤트를 동일한 표시 좌표에서 전달한다.
    fn frame(
        ctx: &egui::Context,
        spec: &mut EditSpec,
        dpi: f32,
        events: Vec<egui::Event>,
        photo_id: &str,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                viewports: [(
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(dpi),
                        ..Default::default()
                    },
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            },
            |ctx| {
                canvas(
                    ctx,
                    &Default::default(),
                    spec,
                    (600, 600),
                    Orientation::NORMAL,
                    photo_id,
                );
            },
        );
    }

    /// 빠른 첫 이동도 눌렀던 점에서 이어지고 DPI별 Escape가 동작 이전 명세를 복원한다.
    #[test]
    fn pointer_first_segment_and_escape_at_three_dpis() {
        for dpi in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            let mut spec = EditSpec::neutral();
            let mut masks = spec.masks();
            masks.0[0] = Mask::new(3).unwrap();
            spec.set_masks(masks);
            let before = spec;
            frame(&ctx, &mut spec, dpi, vec![], "photo-a");
            let area = crate::view::canvas(&ctx).unwrap();
            let start = area.center() - egui::vec2(100., 0.);
            let end = area.center() + egui::vec2(100., 0.);
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                "photo-a",
            );
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![egui::Event::PointerMoved(end)],
                "photo-a",
            );
            assert!(
                spec.masks().0[0].weight([0.5, 0.5]) > 0.99,
                "first segment lost at dpi={dpi}"
            );
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                "photo-a",
            );
            assert_eq!(spec, before);
        }
    }

    /// 래스터 슬롯은 칠하는 동안 명세를 바꾸지 않고, 놓을 때 격자를 카탈로그에 먼저 저장한 뒤
    /// 주소를 바꾼다. Esc는 초안을 버리고 명세를 그대로 둔다. 선분 상한이 없다.
    #[test]
    fn raster_slot_paints_draft_and_commits_on_release() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        crate::mask_grids::set_catalog(Some(db.clone()));
        let empty = crate::mask_grids::store(RasterMask::empty(60, 60).unwrap()).unwrap();
        let mut spec = EditSpec::neutral();
        let mut masks = spec.masks();
        masks.0[0] = Mask::new(3).unwrap().to_raster(empty);
        spec.set_masks(masks);
        let ctx = egui::Context::default();
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        frame(&ctx, &mut spec, 1., vec![], "photo-a");
        let area = crate::view::canvas(&ctx).unwrap();
        let (start, end) = (
            area.center() - egui::vec2(100., 0.),
            area.center() + egui::vec2(100., 0.),
        );
        // 여러 번 긋는 동작도 선분 상한(16) 없이 이어진다.
        for stroke in 0..20 {
            let y = egui::vec2(0., stroke as f32 - 10.);
            let before = spec;
            frame(
                &ctx,
                &mut spec,
                1.,
                vec![egui::Event::PointerMoved(start + y), press(start + y)],
                "photo-a",
            );
            frame(
                &ctx,
                &mut spec,
                1.,
                vec![egui::Event::PointerMoved(end + y)],
                "photo-a",
            );
            assert_eq!(spec, before, "칠하는 동안에는 명세가 그대로다");
            // 화면 미리보기는 칠하는 중인 초안을 기준 주소와 새 세대로 받는다.
            assert!(take_draft_changed(&ctx));
            let preview = paint_draft("photo-a").expect("초안");
            assert_eq!(
                (preview.slot, preview.base),
                (0, before.masks().0[0].raster_id().unwrap())
            );
            assert!(preview.applies(&spec));
            assert!(paint_draft("photo-b").is_none());
            frame(&ctx, &mut spec, 1., vec![release(end + y)], "photo-a");
            assert!(take_draft_changed(&ctx), "확정도 다시 그리게 한다");
            assert!(paint_draft("photo-a").is_none());
            assert!(
                !preview.applies(&spec),
                "확정 뒤 이전 초안은 적용되지 않는다"
            );
        }
        let id = spec.masks().0[0].raster_id().unwrap();
        assert_ne!(id, empty);
        let grid = crate::mask_grids::cached(&id).unwrap();
        assert!(spec.masks().0[0].weight_with([0.5, 0.5], Some(&grid)) > 0.9);
        let stored = photo_catalog::Catalog::open(&db)
            .unwrap()
            .mask_raster(&photo_catalog::MaskRasterId(id))
            .unwrap();
        assert_eq!(stored.as_ref(), Some(&*grid), "저장된 격자만 참조한다");
        // Esc는 초안을 버리고 명세를 바꾸지 않는다.
        let before = spec;
        let low = egui::vec2(0., 150.);
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![egui::Event::PointerMoved(start + low), press(start + low)],
            "photo-a",
        );
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![egui::Event::PointerMoved(end + low)],
            "photo-a",
        );
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            "photo-a",
        );
        assert_eq!(spec, before);
        assert!(draft_lock().is_none());
        assert!(
            take_draft_changed(&ctx),
            "Esc도 초안 없는 화면으로 되돌린다"
        );
        crate::mask_grids::set_catalog(None);
    }

    /// 같은 포인터가 눌린 채로 사진이 바뀌어도 새 사진에는 선분을 만들지 않는다.
    #[test]
    fn photo_change_cancels_held_pointer() {
        let ctx = egui::Context::default();
        let mut spec = EditSpec::neutral();
        let mut masks = spec.masks();
        masks.0[0] = Mask::new(3).unwrap();
        spec.set_masks(masks);
        let base = spec;
        frame(&ctx, &mut spec, 1., vec![], "photo-a");
        let start = egui::pos2(300., 300.);
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            "photo-a",
        );
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![egui::Event::PointerMoved(egui::pos2(500., 300.))],
            "photo-a",
        );
        assert_ne!(spec, base);
        let mut next = base;
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), true));
        frame(
            &ctx,
            &mut next,
            1.,
            vec![egui::Event::PointerMoved(egui::pos2(550., 300.))],
            "photo-b",
        );
        assert_eq!(next, base);
        assert!(!active(&ctx));
    }
}

#[cfg(test)]
mod leave_tests {
    use super::*;

    /// 도구 종료는 현재 사진의 미완료 획만 취소하고 사진 전환 후 정본을 오염시키지 않는다.
    #[test]
    fn leaving_tool_discards_only_matching_photo_stroke() {
        for same in [true, false] {
            let ctx = egui::Context::default();
            let base = EditSpec::neutral();
            let mut edited = base;
            let mut masks = base.masks();
            masks.0[0] = Mask::new(1).unwrap();
            edited.set_masks(masks);
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("mask-photo"), "one".to_owned());
                d.insert_temp(egui::Id::new("mask-stroke"), (base.masks(), [0.2_f32, 0.3]));
                d.insert_temp(egui::Id::new("mask-draw"), true);
            });
            assert_eq!(
                leave(&ctx, &mut edited, Some(if same { "one" } else { "two" })),
                same
            );
            assert_eq!(edited.masks(), if same { base.masks() } else { masks });
            assert!(!active(&ctx));
            assert!(
                ctx.data(
                    |d| d.get_temp::<(photo_core::masks::Masks, [f32; 2])>(egui::Id::new(
                        "mask-stroke"
                    ))
                )
                .is_none()
            );
        }
    }
}
