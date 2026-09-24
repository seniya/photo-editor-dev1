//! 래스터 마스크 격자의 차분 저장 시제품(roadmap_121 B2, ADR-0121).
//!
//! 칠하기 이력은 획마다 누적 격자 하나를 저장하므로, 부드러운 브러시 101단계가 사진당
//! 23MB까지 커진다(로드맵120 D3). 연속한 격자는 대부분의 칸이 같으므로 직전 격자와의
//! 차분을 deflate로 압축하면 훨씬 작아진다. 이 모듈은 그 코덱과 저장 형태 선택·사슬 복원만
//! 담는다. **DB 형식(v8 `mask_rasters`)은 바꾸지 않았다** — 채택은 실제 사용 자료 뒤다.
//!
//! ## 내용 주소는 바꾸지 않는다
//!
//! 격자 ID는 지금처럼 **전체 격자의 정규 인코딩(PRM1)의 SHA-256**이다. 차분은 저장 형태일
//! 뿐이며 편집 명세의 참조는 그대로다. 그래서
//! - 같은 격자는 어떤 형태로 저장되든 같은 ID를 갖고,
//! - 압축기 버전이 바뀌어 압축 바이트가 달라져도 ID가 흔들리지 않으며,
//! - 무결성은 복원한 격자를 다시 인코딩한 해시가 요청한 ID와 같은지로 확인한다.
//!
//! 압축 바이트의 정규성은 요구하지 않는다(압축기 버전에 묶이기 때문). 대신 해제 크기 상한과
//! 결과 해시로 손상·폭탄 입력을 거부한다.
use crate::MaskRasterId;
use photo_core::raster_mask::RasterMask;

/// 차분 저장 형식의 머리 표식.
const MAGIC: &[u8; 4] = b"PRD1";
/// 표식 4 + 폭 4 + 높이 4 + 부모 ID 32.
const HEADER: usize = 44;
/// deflate 압축 수준. 6은 zlib 기본값으로 속도와 크기의 균형점이다.
const LEVEL: u8 = 6;
/// 한 격자를 복원하기 위해 따라가는 차분 수의 상한. 넘으면 전체로 저장한다.
///
/// 읽기 비용(차분마다 해제 1회)과 저장 크기의 균형이다. 이 값을 넘는 사슬은 손상으로 본다.
pub const MAX_CHAIN: usize = 8;

/// 차분 해독·사슬 복원의 실패 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaError {
    /// 표식·머리글·길이가 형식과 맞지 않는다.
    Malformed,
    /// 차분이 가리키는 부모와 넘겨받은 부모가 다르다(ID 또는 크기).
    ParentMismatch,
    /// 압축 해제에 실패했거나 해제 크기가 격자 칸 수와 다르다.
    Corrupted,
    /// 사슬에 필요한 격자가 저장소에 없다.
    Missing(MaskRasterId),
    /// 사슬이 [`MAX_CHAIN`]을 넘는다(순환 포함).
    ChainTooLong,
    /// 복원한 격자의 해시가 요청한 ID와 다르다.
    HashMismatch,
}

impl std::fmt::Display for DeltaError {
    /// 사용자·로그용 한국어 설명.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed => write!(f, "래스터 차분 형식이 올바르지 않습니다"),
            Self::ParentMismatch => write!(f, "래스터 차분의 부모 격자가 맞지 않습니다"),
            Self::Corrupted => write!(f, "래스터 차분이 손상되었습니다"),
            Self::Missing(id) => write!(f, "래스터 격자를 찾을 수 없습니다: {}", id.hex()),
            Self::ChainTooLong => write!(f, "래스터 차분 사슬이 상한을 넘습니다"),
            Self::HashMismatch => write!(f, "복원한 래스터 격자의 내용 주소가 맞지 않습니다"),
        }
    }
}

impl std::error::Error for DeltaError {}

/// 한 격자의 저장 형태.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredGrid {
    /// 전체 격자의 정규 인코딩(PRM1). 현재 v8 행과 같은 바이트다.
    Full(Vec<u8>),
    /// 부모 격자와의 차분(PRD1).
    Delta {
        /// 차분이 기대는 부모 격자의 ID.
        parent: MaskRasterId,
        /// PRD1 바이트.
        bytes: Vec<u8>,
    },
}

impl StoredGrid {
    /// 저장에 드는 바이트 수.
    pub fn len(&self) -> usize {
        match self {
            Self::Full(bytes) | Self::Delta { bytes, .. } => bytes.len(),
        }
    }

    /// 저장 바이트가 비었는지. 정상 격자는 머리글이 있어 항상 거짓이다.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 부모와 자식의 크기가 같을 때 차분을 인코딩한다. 크기가 다르면 차분을 만들 수 없어 `None`이다.
///
/// 칸별 `child - parent (mod 256)`을 압축한다. 바뀌지 않은 칸은 0이 되어 긴 0 구간으로 압축된다.
/// 같은 입력은 같은 바이트를 낸다(같은 압축기 버전 안에서).
pub fn encode_delta(
    parent_id: &MaskRasterId,
    parent: &RasterMask,
    child: &RasterMask,
) -> Option<Vec<u8>> {
    if (parent.width(), parent.height()) != (child.width(), child.height()) {
        return None;
    }
    let diff: Vec<u8> = child
        .alpha()
        .iter()
        .zip(parent.alpha())
        .map(|(c, p)| c.wrapping_sub(*p))
        .collect();
    let packed = miniz_oxide::deflate::compress_to_vec(&diff, LEVEL);
    let mut bytes = Vec::with_capacity(HEADER + packed.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&child.width().to_le_bytes());
    bytes.extend_from_slice(&child.height().to_le_bytes());
    bytes.extend_from_slice(&parent_id.0);
    bytes.extend_from_slice(&packed);
    Some(bytes)
}

/// 차분 머리글에서 부모 ID와 크기를 읽는다. 사슬을 따라갈 때 부모를 먼저 찾기 위해 쓴다.
pub fn delta_header(bytes: &[u8]) -> Result<(MaskRasterId, u32, u32), DeltaError> {
    if bytes.len() < HEADER || &bytes[..4] != MAGIC {
        return Err(DeltaError::Malformed);
    }
    let width = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let parent = MaskRasterId(bytes[12..HEADER].try_into().unwrap());
    Ok((parent, width, height))
}

/// 부모 격자에 차분을 적용해 자식 격자를 복원한다.
///
/// 해제 크기를 격자 칸 수로 제한하므로 작은 입력이 거대한 출력을 내는 압축 폭탄을 막는다.
/// 결과의 내용 주소 확인은 호출 측([`resolve`])이 한다.
pub fn decode_delta(
    bytes: &[u8],
    parent_id: &MaskRasterId,
    parent: &RasterMask,
) -> Result<RasterMask, DeltaError> {
    let (expected_parent, width, height) = delta_header(bytes)?;
    if expected_parent != *parent_id || (width, height) != (parent.width(), parent.height()) {
        return Err(DeltaError::ParentMismatch);
    }
    let cells = parent.alpha().len();
    let diff = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes[HEADER..], cells)
        .map_err(|_| DeltaError::Corrupted)?;
    if diff.len() != cells {
        return Err(DeltaError::Corrupted);
    }
    let alpha = diff
        .iter()
        .zip(parent.alpha())
        .map(|(d, p)| p.wrapping_add(*d))
        .collect();
    RasterMask::from_alpha(width, height, alpha).map_err(|_| DeltaError::Corrupted)
}

/// 새 격자를 어떤 형태로 저장할지 고른다.
///
/// `parent`는 (부모 ID, 부모 격자, 부모를 복원하는 데 드는 차분 수)다. 다음이면 전체로 저장한다.
/// - 부모가 없거나 크기가 다르다.
/// - 차분으로 저장하면 사슬이 [`MAX_CHAIN`]을 넘는다.
/// - 차분이 전체 인코딩보다 작지 않다(예: 대부분의 칸이 바뀐 경우).
/// - 자식이 부모와 같은 격자다(빈 곳을 지운 획 등). 차분이 자기 자신을 가리키는 순환이 되므로
///   만들지 않는다. 내용 주소가 같아 저장소에는 이미 행이 있고 새로 쓰이지 않는다.
pub fn plan_storage(
    child: &RasterMask,
    parent: Option<(&MaskRasterId, &RasterMask, usize)>,
) -> StoredGrid {
    plan_with_limit(child, parent, MAX_CHAIN)
}

/// [`plan_storage`]의 사슬 상한을 인자로 받는 본체. 상한별 비교 측정에서도 쓴다.
fn plan_with_limit(
    child: &RasterMask,
    parent: Option<(&MaskRasterId, &RasterMask, usize)>,
    limit: usize,
) -> StoredGrid {
    let full = child.encode();
    let Some((parent_id, parent_mask, depth)) = parent else {
        return StoredGrid::Full(full);
    };
    if depth + 1 > limit || MaskRasterId::of(&full) == *parent_id {
        return StoredGrid::Full(full);
    }
    match encode_delta(parent_id, parent_mask, child) {
        Some(bytes) if bytes.len() < full.len() => StoredGrid::Delta {
            parent: *parent_id,
            bytes,
        },
        _ => StoredGrid::Full(full),
    }
}

/// 저장 형태를 따라가 격자를 복원하고 내용 주소를 확인한다.
///
/// `fetch`는 ID로 저장 형태를 돌려준다(없으면 `None`). 차분이면 부모를 먼저 복원한다.
/// 사슬은 [`MAX_CHAIN`]개까지만 따라가며, 그 안의 모든 격자에 대해 해시를 확인한다.
/// 반환값은 (격자, 따라간 차분 수)다.
pub fn resolve(
    id: &MaskRasterId,
    fetch: impl FnMut(&MaskRasterId) -> Option<StoredGrid>,
) -> Result<(RasterMask, usize), DeltaError> {
    resolve_with_limit(id, fetch, MAX_CHAIN)
}

/// [`resolve`]의 사슬 상한을 인자로 받는 본체.
fn resolve_with_limit(
    id: &MaskRasterId,
    mut fetch: impl FnMut(&MaskRasterId) -> Option<StoredGrid>,
    limit: usize,
) -> Result<(RasterMask, usize), DeltaError> {
    // 뿌리(전체 저장)까지 차분을 모은 뒤, 뿌리부터 순서대로 적용한다.
    let mut deltas: Vec<(MaskRasterId, Vec<u8>)> = Vec::new();
    let mut current = *id;
    let root = loop {
        match fetch(&current).ok_or(DeltaError::Missing(current))? {
            StoredGrid::Full(bytes) => {
                if MaskRasterId::of(&bytes) != current {
                    return Err(DeltaError::HashMismatch);
                }
                break RasterMask::decode(&bytes).map_err(|_| DeltaError::Corrupted)?;
            }
            StoredGrid::Delta { parent, bytes } => {
                if deltas.len() == limit {
                    return Err(DeltaError::ChainTooLong);
                }
                // 저장 행이 말하는 부모와 차분 머리글의 부모가 같아야 한다.
                if delta_header(&bytes)?.0 != parent {
                    return Err(DeltaError::ParentMismatch);
                }
                deltas.push((current, bytes));
                current = parent;
            }
        }
    };
    let depth = deltas.len();
    let mut mask = root;
    let mut mask_id = current;
    for (child_id, bytes) in deltas.into_iter().rev() {
        let child = decode_delta(&bytes, &mask_id, &mask)?;
        if MaskRasterId::of(&child.encode()) != child_id {
            return Err(DeltaError::HashMismatch);
        }
        mask = child;
        mask_id = child_id;
    }
    Ok((mask, depth))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// 부드러운 원을 하나 칠한 격자.
    fn painted(w: u32, h: u32, strokes: &[[f32; 7]]) -> RasterMask {
        let mut mask = RasterMask::empty(w, h).unwrap();
        for stroke in strokes {
            assert!(mask.paint_segment(*stroke));
        }
        mask
    }

    /// 격자의 내용 주소.
    fn id_of(mask: &RasterMask) -> MaskRasterId {
        MaskRasterId::of(&mask.encode())
    }

    /// 한 획을 더한 자식은 부모와의 차분으로 정확히 복원되고, 같은 입력은 같은 바이트다.
    #[test]
    fn delta_roundtrips_and_is_deterministic() {
        let parent = painted(257, 131, &[[0.2, 0.2, 0.6, 0.5, 0.08, 0.3, 0.7]]);
        let child = painted(
            257,
            131,
            &[
                [0.2, 0.2, 0.6, 0.5, 0.08, 0.3, 0.7],
                [0.7, 0.8, 0.9, 0.1, 0.05, 0.9, -1.0],
            ],
        );
        let pid = id_of(&parent);
        let bytes = encode_delta(&pid, &parent, &child).unwrap();
        assert_eq!(encode_delta(&pid, &parent, &child).unwrap(), bytes);
        assert_eq!(decode_delta(&bytes, &pid, &parent).unwrap(), child);
        // 같은 격자의 차분은 머리글 + 거의 빈 압축 스트림이다.
        let same = encode_delta(&pid, &parent, &parent).unwrap();
        assert!(same.len() < HEADER + 64, "{}", same.len());
        assert_eq!(decode_delta(&same, &pid, &parent).unwrap(), parent);
    }

    /// 형식·부모·크기·압축 스트림의 불일치와 압축 폭탄을 거부한다.
    #[test]
    fn decode_rejects_mismatch_corruption_and_bombs() {
        let parent = painted(64, 48, &[[0.1, 0.1, 0.9, 0.9, 0.1, 0.5, 1.0]]);
        let child = painted(64, 48, &[[0.1, 0.9, 0.9, 0.1, 0.1, 0.5, 1.0]]);
        let pid = id_of(&parent);
        let bytes = encode_delta(&pid, &parent, &child).unwrap();

        // 크기가 다르면 차분을 만들지 않는다.
        assert!(encode_delta(&pid, &parent, &RasterMask::empty(64, 47).unwrap()).is_none());
        // 표식·길이.
        let mut wrong = bytes.clone();
        wrong[..4].copy_from_slice(b"PRM1");
        assert_eq!(
            decode_delta(&wrong, &pid, &parent),
            Err(DeltaError::Malformed)
        );
        assert_eq!(
            decode_delta(&bytes[..HEADER - 1], &pid, &parent),
            Err(DeltaError::Malformed)
        );
        // 다른 부모 ID, 다른 크기의 부모.
        let other = MaskRasterId([7; 32]);
        assert_eq!(
            decode_delta(&bytes, &other, &parent),
            Err(DeltaError::ParentMismatch)
        );
        let small = RasterMask::empty(32, 48).unwrap();
        assert_eq!(
            decode_delta(&bytes, &pid, &small),
            Err(DeltaError::ParentMismatch)
        );
        // 잘린 압축 스트림.
        assert_eq!(
            decode_delta(&bytes[..bytes.len() - 3], &pid, &parent),
            Err(DeltaError::Corrupted)
        );
        // 칸 수보다 크게 풀리는 스트림(폭탄)과 작게 풀리는 스트림.
        for len in [64 * 48 + 1, 64 * 48 * 100, 10] {
            let mut bomb = bytes[..HEADER].to_vec();
            bomb.extend(miniz_oxide::deflate::compress_to_vec(&vec![0; len], LEVEL));
            assert_eq!(
                decode_delta(&bomb, &pid, &parent),
                Err(DeltaError::Corrupted),
                "{len}"
            );
        }
    }

    /// 부모 없음·사슬 상한·차분이 더 큰 경우는 전체로, 그 밖에는 차분으로 저장한다.
    #[test]
    fn plan_prefers_smaller_form_within_chain_limit() {
        let parent = painted(300, 200, &[[0.3, 0.3, 0.7, 0.7, 0.1, 0.4, 0.8]]);
        let child = painted(
            300,
            200,
            &[
                [0.3, 0.3, 0.7, 0.7, 0.1, 0.4, 0.8],
                [0.1, 0.9, 0.2, 0.8, 0.03, 0.9, 1.0],
            ],
        );
        let pid = id_of(&parent);
        assert!(matches!(plan_storage(&child, None), StoredGrid::Full(b) if b == child.encode()));
        let delta = plan_storage(&child, Some((&pid, &parent, 0)));
        assert!(matches!(&delta, StoredGrid::Delta { parent, .. } if *parent == pid));
        assert!(delta.len() < child.encode().len());
        assert!(matches!(
            plan_storage(&child, Some((&pid, &parent, MAX_CHAIN - 1))),
            StoredGrid::Delta { .. }
        ));
        assert!(matches!(
            plan_storage(&child, Some((&pid, &parent, MAX_CHAIN))),
            StoredGrid::Full(_)
        ));
        // 부모와 같은 격자는 자기 자신을 가리키는 차분을 만들지 않는다.
        assert!(matches!(
            plan_storage(&parent, Some((&pid, &parent, 0))),
            StoredGrid::Full(b) if b == parent.encode()
        ));
        // 크기가 다른 부모.
        let other = RasterMask::empty(300, 199).unwrap();
        assert!(matches!(
            plan_storage(&child, Some((&id_of(&other), &other, 0))),
            StoredGrid::Full(_)
        ));
        // 잡음 부모에서 빈 격자로 지우면 차분은 잡음만큼 크고 전체(빈 격자 RLE)는 작다.
        let noise = RasterMask::from_alpha(
            300,
            200,
            (0..300u32 * 200)
                .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
                .collect(),
        )
        .unwrap();
        let empty = RasterMask::empty(300, 200).unwrap();
        assert!(matches!(
            plan_storage(&empty, Some((&id_of(&noise), &noise, 0))),
            StoredGrid::Full(b) if b == empty.encode()
        ));
    }

    /// 계획대로 저장한 이력을 저장소처럼 흉내 낸다. 내용 주소가 이미 있으면 새로 쓰지 않고
    /// (실제 `put_mask_raster`와 같다), 깊이는 **실제로 저장된 행**의 사슬 길이를 쓴다.
    fn store_history(
        steps: &[RasterMask],
        limit: usize,
    ) -> (HashMap<MaskRasterId, StoredGrid>, Vec<MaskRasterId>) {
        let mut store = HashMap::new();
        let mut depth_of: HashMap<MaskRasterId, usize> = HashMap::new();
        let mut ids = Vec::new();
        let mut previous: Option<(MaskRasterId, RasterMask)> = None;
        for mask in steps {
            let id = id_of(mask);
            if let std::collections::hash_map::Entry::Vacant(slot) = store.entry(id) {
                let parent = previous.as_ref().map(|(pid, p)| (pid, p, depth_of[pid]));
                let stored = plan_with_limit(mask, parent, limit);
                let depth = match &stored {
                    StoredGrid::Full(_) => 0,
                    StoredGrid::Delta { parent, .. } => depth_of[parent] + 1,
                };
                slot.insert(stored);
                depth_of.insert(id, depth);
            }
            ids.push(id);
            previous = Some((id, mask.clone()));
        }
        (store, ids)
    }

    /// 여러 단계 이력을 사슬로 저장해도 모든 단계가 정확히 복원되고 사슬은 상한 안이다.
    #[test]
    fn resolve_follows_chains_and_bounds_depth() {
        let mut mask = RasterMask::empty(160, 120).unwrap();
        let mut steps = Vec::new();
        for i in 0..20 {
            let t = i as f32 / 20.;
            assert!(mask.paint_segment([t, 0.2, 1. - t, 0.8, 0.04, 0.6, 0.9]));
            steps.push(mask.clone());
        }
        let (store, ids) = store_history(&steps, MAX_CHAIN);
        let mut deepest = 0;
        for (id, expected) in ids.iter().zip(&steps) {
            let (actual, depth) = resolve(id, |k| store.get(k).cloned()).unwrap();
            assert_eq!(&actual, expected);
            assert!(depth <= MAX_CHAIN);
            deepest = deepest.max(depth);
        }
        assert_eq!(
            deepest, MAX_CHAIN,
            "상한까지 차분을 쓰고 그 뒤 전체로 끊는다"
        );
    }

    /// 부모 누락·손상된 차분·주소 불일치·순환 사슬을 오류로 알린다.
    #[test]
    fn resolve_rejects_missing_corrupt_and_cyclic_chains() {
        let a = painted(80, 60, &[[0.2, 0.2, 0.8, 0.8, 0.1, 0.5, 1.0]]);
        let b = painted(
            80,
            60,
            &[
                [0.2, 0.2, 0.8, 0.8, 0.1, 0.5, 1.0],
                [0.8, 0.2, 0.2, 0.8, 0.1, 0.5, 1.0],
            ],
        );
        let (ia, ib) = (id_of(&a), id_of(&b));
        let delta = encode_delta(&ia, &a, &b).unwrap();
        let mut store = HashMap::from([
            (ia, StoredGrid::Full(a.encode())),
            (
                ib,
                StoredGrid::Delta {
                    parent: ia,
                    bytes: delta.clone(),
                },
            ),
        ]);
        assert_eq!(
            resolve(&ib, |k| store.get(k).cloned()).unwrap(),
            (b.clone(), 1)
        );

        // 부모 누락.
        let without_parent = HashMap::from([(ib, store[&ib].clone())]);
        assert_eq!(
            resolve(&ib, |k| without_parent.get(k).cloned()),
            Err(DeltaError::Missing(ia))
        );
        // 다른 격자의 차분을 이 ID에 저장한 경우(해시 불일치).
        let c = painted(80, 60, &[[0.5, 0.1, 0.5, 0.9, 0.2, 0.5, 1.0]]);
        store.insert(
            ib,
            StoredGrid::Delta {
                parent: ia,
                bytes: encode_delta(&ia, &a, &c).unwrap(),
            },
        );
        assert_eq!(
            resolve(&ib, |k| store.get(k).cloned()),
            Err(DeltaError::HashMismatch)
        );
        // 전체 행의 바이트가 ID와 다른 경우.
        store.insert(ia, StoredGrid::Full(c.encode()));
        assert_eq!(
            resolve(&ia, |k| store.get(k).cloned()),
            Err(DeltaError::HashMismatch)
        );
        // 행의 부모와 머리글의 부모가 다른 경우.
        let lying = HashMap::from([(
            ib,
            StoredGrid::Delta {
                parent: MaskRasterId([9; 32]),
                bytes: delta.clone(),
            },
        )]);
        assert_eq!(
            resolve(&ib, |k| lying.get(k).cloned()),
            Err(DeltaError::ParentMismatch)
        );
        // 자기 자신을 부모로 삼는 순환 사슬은 상한에서 멈춘다.
        let mut cyclic_bytes = delta.clone();
        cyclic_bytes[12..HEADER].copy_from_slice(&ib.0);
        let cyclic = HashMap::from([(
            ib,
            StoredGrid::Delta {
                parent: ib,
                bytes: cyclic_bytes,
            },
        )]);
        assert_eq!(
            resolve(&ib, |k| cyclic.get(k).cloned()),
            Err(DeltaError::ChainTooLong)
        );
    }

    /// 로드맵120 D3와 같은 합성 획으로 101단계 이력의 저장 크기와 복원 시간을 잰다.
    ///
    /// 전체 저장(현재 v8)과 계획 저장(차분 + 사슬 상한)을 비교한다. 격자 크기는 6000×4000
    /// 원본의 기본 격자(긴 변 1024)다. 합성 상한이며 실제 사용 자료가 아니다.
    #[test]
    #[ignore = "roadmap_121 B2 격자 이력 차분 저장 측정(release 권장)"]
    fn raster_history_delta_probe() {
        let (width, height) = (1024u32, 683u32);
        let mut seed = 0x9e37_79b9_u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let kinds = [
            ("soft_large", (0.05, 0.12), 0.2, 0.6, 12),
            ("hard_small", (0.01, 0.03), 0.9, 1.0, 24),
            ("mixed_erase", (0.02, 0.08), 0.5, 0.8, 16),
        ];
        for (name, (r0, r1), hardness, opacity, segments) in kinds {
            let mut grid = RasterMask::empty(width, height).unwrap();
            let mut steps = Vec::new();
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
                steps.push(grid.clone());
            }
            let full: u64 = steps.iter().map(|m| m.encode().len() as u64).sum();
            for limit in [4, MAX_CHAIN, 16, 32] {
                let started = std::time::Instant::now();
                let (store, ids) = store_history(&steps, limit);
                let encode_ms = started.elapsed().as_secs_f64() * 1e3;
                let planned: u64 = store.values().map(|s| s.len() as u64).sum();
                let deltas = store
                    .values()
                    .filter(|s| matches!(s, StoredGrid::Delta { .. }))
                    .count();
                // 각 단계를 3회 복원해 가장 빠른 값을 그 단계의 비용으로 본다(잡음 제거).
                let mut worst_ms = 0f64;
                let mut worst_depth = 0;
                for id in &ids {
                    let mut best = f64::MAX;
                    let mut depth = 0;
                    for _ in 0..3 {
                        let started = std::time::Instant::now();
                        depth = resolve_with_limit(id, |k| store.get(k).cloned(), limit)
                            .unwrap()
                            .1;
                        best = best.min(started.elapsed().as_secs_f64() * 1e3);
                    }
                    if best > worst_ms {
                        (worst_ms, worst_depth) = (best, depth);
                    }
                }
                println!(
                    "raster_delta kind={name} limit={limit} grid={width}x{height} full101_bytes={full} \
                     planned101_bytes={planned} ratio={:.1} delta_rows={deltas}/{} x100_photos_bytes={} \
                     encode_all_ms={encode_ms:.1} worst_resolve_ms={worst_ms:.2} at_depth={worst_depth}",
                    full as f64 / planned as f64,
                    store.len(),
                    planned * 100
                );
            }
        }
    }
}
