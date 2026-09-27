//! 래스터 마스크 격자의 프로세스 공용 등록부와 렌더 직전 GPU 준비.
//!
//! 편집 명세는 격자의 내용 주소만 담는다(ADR-0114). 현상 경로는 카탈로그를 모르므로,
//! 화면이 만든 격자와 카탈로그에서 읽은 격자를 여기에 모으고, 렌더 직전에 명세의 주소로
//! 찾아 GPU에 올린다. 등록부에 없으면 현재 카탈로그에서 한 번 읽는다. 누락을 조용히 다른
//! 격자로 대체하지 않는다: 화면은 덮음 0으로 그리며 경고를 남기고, 출력은 거부한다.
use photo_catalog::{Catalog, MaskRasterId};
use photo_core::{
    edit::EditSpec,
    masks::{MASK_COUNT, RasterId},
    raster_mask::RasterMask,
};
use photo_gpu::{DevelopPipeline, DevelopTargets, GpuContext};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// 등록부가 CPU에 들고 있는 격자 바이트 상한. 4096² 격자 네 개를 담는다.
pub const BUDGET_BYTES: u64 = 64 * 1024 * 1024;

/// 최근 사용 순서로 제한한 격자 등록부.
#[derive(Default)]
struct Registry {
    grids: HashMap<RasterId, Arc<RasterMask>>,
    order: VecDeque<RasterId>,
    bytes: u64,
    catalog: Option<PathBuf>,
    /// 이 카탈로그에서 이번 세션에 저장·읽은 모든 주소. 등록부에서 밀려나도 남긴다.
    /// 메모리의 초안·세션 이력이 참조할 수 있으므로 격자 정리에서 보존한다.
    seen: std::collections::HashSet<RasterId>,
}

impl Registry {
    /// 격자를 넣고 상한을 넘는 오래된 항목을 뺀다. 방금 넣은 항목은 남긴다.
    fn insert(&mut self, id: RasterId, grid: Arc<RasterMask>) {
        self.seen.insert(id);
        if self.grids.contains_key(&id) {
            self.touch(id);
            return;
        }
        self.bytes += grid.alpha().len() as u64;
        self.grids.insert(id, grid);
        self.order.push_back(id);
        while self.bytes > BUDGET_BYTES && self.order.len() > 1 {
            let old = self.order.pop_front().expect("길이 확인");
            if let Some(g) = self.grids.remove(&old) {
                self.bytes -= g.alpha().len() as u64;
            }
        }
    }

    /// 사용 순서를 갱신한다.
    fn touch(&mut self, id: RasterId) {
        if let Some(i) = self.order.iter().position(|x| *x == id) {
            self.order.remove(i);
            self.order.push_back(id);
        }
    }
}

/// 전역 등록부. 테스트 빌드에서는 병렬 테스트의 카탈로그 전환이 서로 섞이지 않도록
/// 스레드마다 따로 둔다.
fn registry() -> &'static Mutex<Registry> {
    #[cfg(test)]
    {
        thread_local! {
            static LOCAL: &'static Mutex<Registry> = Box::leak(Box::default());
        }
        LOCAL.with(|r| *r)
    }
    #[cfg(not(test))]
    {
        static REGISTRY: std::sync::OnceLock<Mutex<Registry>> = std::sync::OnceLock::new();
        REGISTRY.get_or_init(Default::default)
    }
}

/// 잠금 중독은 등록부 내용이 격자 사본뿐이므로 그대로 이어 쓴다.
fn lock_in(registry: &Mutex<Registry>) -> std::sync::MutexGuard<'_, Registry> {
    registry.lock().unwrap_or_else(|e| e.into_inner())
}

/// 누락 조회를 위한 현재 카탈로그. 카탈로그가 바뀌면 이전 카탈로그의 격자를 비운다.
pub fn set_catalog(path: Option<PathBuf>) {
    set_catalog_in(registry(), path);
}

/// [`set_catalog`]의 등록부 지정판.
fn set_catalog_in(registry: &Mutex<Registry>, path: Option<PathBuf>) {
    let mut registry = lock_in(registry);
    if registry.catalog != path {
        *registry = Registry {
            catalog: path,
            ..Default::default()
        };
    }
}

/// 이번 세션에 현재 카탈로그에서 저장·읽은 격자 주소(격자 정리의 추가 보존 집합).
pub fn session_ids() -> std::collections::HashSet<MaskRasterId> {
    session_ids_in(registry())
}

/// [`session_ids`]의 등록부 지정판.
fn session_ids_in(registry: &Mutex<Registry>) -> std::collections::HashSet<MaskRasterId> {
    lock_in(registry)
        .seen
        .iter()
        .map(|id| MaskRasterId(*id))
        .collect()
}

/// 격자의 내용 주소(카탈로그와 같은 SHA-256).
#[cfg(test)]
fn id_of(grid: &RasterMask) -> RasterId {
    MaskRasterId::of(&grid.encode()).0
}

/// 새 격자를 현재 카탈로그에 먼저 저장하고 등록한다. 편집 저장은 저장된 격자만 참조할
/// 수 있으므로(카탈로그 계약), 명세에 주소를 넣기 전에 반드시 이 함수를 거친다.
pub fn store(grid: RasterMask) -> Result<RasterId, String> {
    store_in(registry(), grid)
}

/// [`store`]의 등록부 지정판.
fn store_in(registry: &Mutex<Registry>, grid: RasterMask) -> Result<RasterId, String> {
    let path = lock_in(registry)
        .catalog
        .clone()
        .ok_or("카탈로그가 열려 있지 않아 마스크 격자를 저장할 수 없습니다.")?;
    let id = Catalog::open(&path)
        .and_then(|mut c| c.put_mask_raster(&grid))
        .map_err(|e| format!("마스크 격자 저장: {e}"))?
        .0;
    lock_in(registry).insert(id, Arc::new(grid));
    Ok(id)
}

/// 새 격자의 기본 크기: 활성 센서 비율을 유지하고 긴 변을 1024칸 이하로 둔다.
/// 해상도 정책은 실제 수동/모델 마스크 자료로 다시 정한다(research-agenda 114).
pub fn grid_size(sensor: (u32, u32)) -> (u32, u32) {
    let long = sensor.0.max(sensor.1).max(1);
    let edge = long.min(1024);
    let scale = |v: u32| ((u64::from(v) * u64::from(edge)).div_ceil(u64::from(long)) as u32).max(1);
    (scale(sensor.0), scale(sensor.1))
}

/// 등록부에서 격자를 찾는다(카탈로그 조회 없음).
pub fn cached(id: &RasterId) -> Option<Arc<RasterMask>> {
    cached_in(registry(), id)
}

/// [`cached`]의 등록부 지정판.
fn cached_in(registry: &Mutex<Registry>, id: &RasterId) -> Option<Arc<RasterMask>> {
    let mut registry = lock_in(registry);
    let grid = registry.grids.get(id).cloned();
    if grid.is_some() {
        registry.touch(*id);
    }
    grid
}

/// 격자 슬롯 배열과 누락 수.
type Resolved = ([Option<Arc<RasterMask>>; MASK_COUNT], usize);

/// 명세의 래스터 슬롯 격자를 모은다. 등록부에 없으면 현재 카탈로그에서 읽어 등록한다.
/// 둘째 값은 끝내 찾지 못한 슬롯 수다. 손상 행은 오류로 알린다.
pub fn resolve(spec: &EditSpec) -> Result<Resolved, String> {
    resolve_in(registry(), spec)
}

/// [`resolve`]의 등록부 지정판.
fn resolve_in(registry: &Mutex<Registry>, spec: &EditSpec) -> Result<Resolved, String> {
    let mut out: [Option<Arc<RasterMask>>; MASK_COUNT] = Default::default();
    let mut missing = 0;
    let catalog = lock_in(registry).catalog.clone();
    let mut opened: Option<Catalog> = None;
    for (slot, id) in spec.masks().raster_ids().into_iter().enumerate() {
        let Some(id) = id else { continue };
        if let Some(grid) = cached_in(registry, &id) {
            out[slot] = Some(grid);
            continue;
        }
        let Some(path) = catalog.as_ref() else {
            missing += 1;
            continue;
        };
        if opened.is_none() {
            opened = Some(Catalog::open(path).map_err(|e| format!("마스크 격자 카탈로그: {e}"))?);
        }
        let found = opened
            .as_ref()
            .expect("방금 열었다")
            .mask_raster(&MaskRasterId(id))
            .map_err(|e| format!("마스크 격자: {e}"))?;
        match found {
            Some(grid) => {
                let grid = Arc::new(grid);
                lock_in(registry).insert(id, grid.clone());
                out[slot] = Some(grid);
            }
            None => missing += 1,
        }
    }
    Ok((out, missing))
}

/// 칠하는 중인 저장 전 격자. 화면 미리보기만 이 격자로 그리고 저장·출력은 무시한다.
#[derive(Clone)]
pub struct PaintDraft {
    /// 칠하는 슬롯.
    pub slot: usize,
    /// 칠하기 시작할 때 슬롯이 참조하던 주소. 명세의 슬롯 주소가 이와 같을 때만 적용한다.
    pub base: RasterId,
    /// 획이 바뀔 때마다 늘어나는 0이 아닌 세대. GPU 재업로드 판단에 쓴다.
    pub generation: u64,
    pub grid: Arc<RasterMask>,
}

impl PaintDraft {
    /// 이 초안이 명세의 슬롯에 적용되는지.
    pub fn applies(&self, spec: &EditSpec) -> bool {
        self.slot < MASK_COUNT && spec.masks().0[self.slot].raster_id() == Some(self.base)
    }
}

/// 같은 주소를 쓰는 타깃이 이미 완전히 준비되어 있으면 아무것도 하지 않는다. 그렇지 않으면
/// 격자를 찾아 올린다. `require`이면 누락 격자가 있을 때 오류로 거부한다(출력 경로).
/// `draft`는 화면 경로에서만 주며, 적용되면 해당 슬롯을 초안 격자로 바꿔 올린다.
/// 반환값은 누락 슬롯 수다(화면 경고용).
pub fn prepare(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    targets: &DevelopTargets,
    spec: &EditSpec,
    require: bool,
    draft: Option<&PaintDraft>,
) -> Result<usize, String> {
    let draft = draft.filter(|d| !require && d.generation != 0 && d.applies(spec));
    let tag = draft.map_or(0, |d| d.generation);
    if targets.mask_rasters_ready_tagged(spec.masks(), tag) {
        return Ok(0);
    }
    let (mut grids, mut missing) = resolve(spec)?;
    if require && missing > 0 {
        return Err("참조한 래스터 마스크 격자를 찾을 수 없습니다.".into());
    }
    if let Some(d) = draft {
        if grids[d.slot].is_none() {
            missing -= 1;
        }
        grids[d.slot] = Some(d.grid.clone());
    }
    let refs: [Option<&RasterMask>; MASK_COUNT] = std::array::from_fn(|i| grids[i].as_deref());
    pipeline
        .set_mask_rasters_tagged(ctx, targets, spec.masks(), &refs, tag)
        .map_err(|e| format!("마스크 격자 준비: {e}"))?;
    Ok(missing)
}

/// 출력 경로용: 명세의 격자를 모두 찾아 참조 배열로 넘긴다. 누락이면 거부한다.
pub fn required(spec: &EditSpec) -> Result<[Option<Arc<RasterMask>>; MASK_COUNT], String> {
    let (grids, missing) = resolve(spec)?;
    if missing > 0 {
        return Err("참조한 래스터 마스크 격자를 찾을 수 없습니다.".into());
    }
    Ok(grids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::masks::{Mask, Masks};

    /// 슬롯0에 래스터 참조를 둔 명세.
    fn spec_for(id: RasterId) -> EditSpec {
        let mut spec = EditSpec::neutral();
        let mut masks = Masks::default();
        masks.0[0] = Mask::raster(id);
        spec.set_masks(masks);
        spec
    }

    /// 등록부에 없으면 현재 카탈로그에서 읽고, 카탈로그에도 없으면 누락으로 센다.
    /// 카탈로그를 바꾸면 이전 격자는 다시 보이지 않는다. 전역 상태 대신 지역 등록부를 쓴다.
    #[test]
    fn resolve_uses_registry_then_catalog_and_reports_missing() {
        let registry = Mutex::new(Registry::default());
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let stored = RasterMask::from_alpha(3, 2, vec![1, 2, 3, 4, 5, 6]).unwrap();
        let id = Catalog::open(&db)
            .unwrap()
            .put_mask_raster(&stored)
            .unwrap()
            .0;
        assert_eq!(id, id_of(&stored));
        assert_eq!(resolve_in(&registry, &spec_for(id)).unwrap().1, 1);
        set_catalog_in(&registry, Some(db.clone()));
        let (grids, missing) = resolve_in(&registry, &spec_for(id)).unwrap();
        assert_eq!(missing, 0);
        assert_eq!(grids[0].as_deref(), Some(&stored));
        assert!(
            cached_in(&registry, &id).is_some(),
            "카탈로그에서 읽은 격자를 등록한다"
        );
        let painted = RasterMask::from_alpha(1, 1, vec![9]).unwrap();
        let painted_id = id_of(&painted);
        lock_in(&registry).insert(painted_id, Arc::new(painted));
        assert_eq!(resolve_in(&registry, &spec_for(painted_id)).unwrap().1, 0);
        set_catalog_in(&registry, Some(dir.path().join("other.sqlite")));
        assert!(
            cached_in(&registry, &painted_id).is_none(),
            "카탈로그 전환 시 비운다"
        );
        assert_eq!(resolve_in(&registry, &spec_for([7; 32])).unwrap().1, 1);
        // 래스터 없는 명세는 아무것도 찾지 않는다.
        assert_eq!(resolve_in(&registry, &EditSpec::neutral()).unwrap().1, 0);
    }

    /// 기본 격자 크기는 비율을 유지하고 긴 변 1024를 넘지 않는다.
    #[test]
    fn grid_size_keeps_aspect_and_caps_long_edge() {
        assert_eq!(grid_size((6000, 4000)), (1024, 683));
        assert_eq!(grid_size((4000, 6000)), (683, 1024));
        assert_eq!(grid_size((300, 200)), (300, 200));
        assert_eq!(grid_size((0, 0)), (1, 1));
    }

    /// 카탈로그 없이는 격자를 저장하지 않고, 저장한 격자는 카탈로그와 등록부 모두에 있다.
    #[test]
    fn store_writes_catalog_before_registering() {
        let registry = Mutex::new(Registry::default());
        let grid = RasterMask::from_alpha(2, 2, vec![0, 50, 100, 150]).unwrap();
        assert!(store_in(&registry, grid.clone()).is_err());
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        set_catalog_in(&registry, Some(db.clone()));
        let id = store_in(&registry, grid.clone()).unwrap();
        assert_eq!(id, id_of(&grid));
        assert!(cached_in(&registry, &id).is_some());
        assert_eq!(
            Catalog::open(&db)
                .unwrap()
                .mask_raster(&MaskRasterId(id))
                .unwrap(),
            Some(grid)
        );
    }

    /// 상한을 넘으면 가장 오래 쓰지 않은 격자부터 뺀다.
    #[test]
    fn registry_evicts_least_recent_over_budget() {
        let mut registry = Registry::default();
        let edge = 4096;
        let big = |v: u8| {
            Arc::new(RasterMask::from_alpha(edge, edge, vec![v; (edge * edge) as usize]).unwrap())
        };
        for v in 0..4 {
            registry.insert([v; 32], big(v));
        }
        registry.touch([0; 32]);
        registry.insert([9; 32], big(9));
        assert!(registry.bytes <= BUDGET_BYTES);
        assert!(registry.grids.contains_key(&[0; 32]));
        assert!(!registry.grids.contains_key(&[1; 32]));
        assert!(registry.grids.contains_key(&[9; 32]));
        assert!(
            registry.seen.contains(&[1; 32]),
            "밀려난 격자도 세션 보존 집합에 남는다"
        );
        let shared = Mutex::new(registry);
        assert_eq!(session_ids_in(&shared).len(), 5);
        set_catalog_in(&shared, Some(PathBuf::from("other.sqlite")));
        assert!(session_ids_in(&shared).is_empty());
    }

    /// 획을 놓을 때마다 누적 격자 하나가 저장되는 방식으로 101단계 이력의 격자 바이트를 잰다.
    ///
    /// 로드맵120 D3의 합성 상한이다. 실제 사용 자료가 아니므로 해상도·보관 정책의 근거는
    /// "획 형태별 범위"까지만이다. 결정적 LCG로 획 위치를 고른다.
    #[test]
    #[ignore = "로드맵120 격자 이력 크기 측정"]
    fn raster_history_growth_probe() {
        let (width, height) = grid_size((6000, 4000));
        let mut seed = 0x9e37_79b9_u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        // (이름, 반경 범위, 경도, 불투명도, 획 하나의 선분 수)
        let kinds = [
            ("soft_large", (0.05, 0.12), 0.2, 0.6, 12),
            ("hard_small", (0.01, 0.03), 0.9, 1.0, 24),
            ("mixed_erase", (0.02, 0.08), 0.5, 0.8, 16),
        ];
        for (name, (r0, r1), hardness, opacity, segments) in kinds {
            let mut grid = RasterMask::empty(width, height).unwrap();
            let mut total = 0u64;
            let mut largest = 0usize;
            let mut marks = Vec::new();
            for step in 1..=101 {
                let radius = r0 + (r1 - r0) * next();
                let sign = if name == "mixed_erase" && step % 4 == 0 {
                    -1.
                } else {
                    1.
                };
                let (mut x, mut y) = (next(), next());
                for _ in 0..segments {
                    let (nx, ny) = (
                        (x + (next() - 0.5) * 0.1).clamp(0., 1.),
                        (y + (next() - 0.5) * 0.1).clamp(0., 1.),
                    );
                    assert!(grid.paint_segment([x, y, nx, ny, radius, hardness, sign * opacity]));
                    (x, y) = (nx, ny);
                }
                let bytes = grid.encode().len();
                total += bytes as u64;
                largest = largest.max(bytes);
                if [1, 10, 50, 101].contains(&step) {
                    marks.push(format!("step{step}={bytes}"));
                }
                // `RASTER_PROBE_DUMP`가 있으면 원 격자를 남겨 다른 압축 방식과 비교한다.
                if let Ok(dir) = std::env::var("RASTER_PROBE_DUMP")
                    && [49, 50, 100, 101].contains(&step)
                {
                    std::fs::write(format!("{dir}/{name}-{step}.alpha"), grid.alpha()).unwrap();
                }
            }
            println!(
                "raster_history kind={name} grid={width}x{height} {} largest={largest} history101_bytes={total} x100_photos_bytes={}",
                marks.join(" "),
                total * 100
            );
        }
        // 이웃 칸이 모두 다른 최악 입력(RLE 이득 없음).
        let noise = RasterMask::from_alpha(
            width,
            height,
            (0..width * height)
                .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
                .collect(),
        )
        .unwrap();
        println!(
            "raster_history kind=noise_worst grid={width}x{height} bytes={} history101_bytes={}",
            noise.encode().len(),
            noise.encode().len() as u64 * 101
        );
    }
}
