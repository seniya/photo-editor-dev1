// blit.wgsl — 현상해 둔 타일 텍스처를 화면 서피스에 옮긴다.
//
// 왜 복사가 아니라 렌더 패스인가:
// `copy_texture_to_texture`는 두 텍스처의 포맷이 **정확히 같아야** 한다. 그런데
// 파이프라인 출력은 `Rgba8Unorm`이고, 실측 결과 Linux/X11/Vulkan 서피스는
// `Bgra8Unorm`만 지원한다. 두 포맷은 채널 순서가 달라 복사 호환이 아니므로 복사
// 경로를 쓸 수 없다. 렌더 패스는 포맷 변환을 하드웨어가 처리하므로 어떤 서피스
// 포맷에서도 동작한다.
//
// 배치는 `set_viewport`로 한다. 타일마다 뷰포트를 그 타일의 위치로 옮기고 화면을
// 덮는 삼각형 하나를 그리면, 정점 데이터 없이 정확한 위치에 그려진다.

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) index: u32, @builtin(instance_index) orientation: u32) -> VsOut {
    // 뷰포트를 덮는 큰 삼각형 하나. 사각형(삼각형 2개)보다 정점이 적고 결과는 같다.
    //
    // 배열을 동적 인덱스로 읽지 않고 분기로 고른다. WGSL 명세상 함수 지역 배열의
    // 동적 인덱싱은 허용되지만, 이 프로젝트는 D3D12의 FXC가 **벡터** 동적 인덱싱을
    // 거부하는 문제를 이미 겪었다(develop.wgsl 참고). 백엔드 컴파일러의 재량이
    // 남아 있는 형태를 아예 쓰지 않는 편이 안전하다.
    var xy = vec2<f32>(-1.0, -1.0);
    if index == 1u {
        xy = vec2<f32>(3.0, -1.0);
    } else if index == 2u {
        xy = vec2<f32>(-1.0, 3.0);
    }

    var out: VsOut;
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    // NDC(-1~1, y가 위쪽)를 UV(0~1, y가 아래쪽)로 옮긴다. y를 뒤집지 않으면 상하가
    // 반전된 화면이 나온다 — 오류 없이 조용히 틀리는 종류다.
    out.uv = vec2<f32>((xy.x + 1.0) * 0.5, (1.0 - xy.y) * 0.5);
    // 표시 좌표에서 센서 타일 UV로 역변환한다. Orientation::source_coords와 같은 순서다.
    if (orientation & 4u) != 0u { out.uv = out.uv.yx; }
    if (orientation & 1u) != 0u { out.uv.x = 1.0 - out.uv.x; }
    if (orientation & 2u) != 0u { out.uv.y = 1.0 - out.uv.y; }
    return out;
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    // 타일 크기와 뷰포트 크기가 같으므로 1:1 대응이다. 표본기는 nearest를 쓴다 —
    // 확대·축소가 없는 경로에서 선형 보간은 이득 없이 흐릿함만 만든다.
    return textureSample(src, samp, in.uv);
}

// CPU의 공통 구도 변환이 만든 위치와 원본 타일 UV를 그대로 전달한다.
// `w`는 원근 변형(E8)의 동차 좌표다. 위치에 w를 곱해 두었으므로 하드웨어의 원근 보정 보간이
// 타일 안을 호모그래피대로 정확히 채운다. 원근이 없으면 1이다.
@vertex
fn vs_edit(@location(0) position: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) w: f32, @location(3) spots: f32) -> EditOut {
    var out: EditOut;
    out.pos = vec4<f32>(position, 0.0, w);
    out.uv = uv;
    out.spots = spots;
    return out;
}

struct EditOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // 먼지 찾기(Visualize Spots, G6) 문턱값. 0이면 끈다. 정점마다 같은 값이다.
    @location(1) @interpolate(flat) spots: f32,
};

/// 표시 텍스처 한 점의 밝기(부호화 값).
fn spot_luma(p: vec2<i32>, size: vec2<i32>) -> f32 {
    let q = clamp(p, vec2<i32>(0), size - vec2<i32>(1));
    return dot(textureLoad(src, q, 0).rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
}

/// 편집 표시. 먼지 찾기가 켜지면 둘레 평균과의 차이(고주파)를 흰색으로 보여 준다(Lightroom Visualize Spots).
@fragment
fn fs_edit(in: EditOut) -> @location(0) vec4<f32> {
    if in.spots <= 0.0 {
        return textureSample(src, samp, in.uv);
    }
    let size = vec2<i32>(textureDimensions(src));
    let p = vec2<i32>(in.uv * vec2<f32>(size));
    // 반경 2 둘레 8점의 평균. 먼지처럼 작고 둥근 얼룩과 가장자리가 튄다.
    var ring = 0.0;
    ring += spot_luma(p + vec2<i32>(-2, 0), size);
    ring += spot_luma(p + vec2<i32>(2, 0), size);
    ring += spot_luma(p + vec2<i32>(0, -2), size);
    ring += spot_luma(p + vec2<i32>(0, 2), size);
    ring += spot_luma(p + vec2<i32>(-2, -2), size);
    ring += spot_luma(p + vec2<i32>(2, -2), size);
    ring += spot_luma(p + vec2<i32>(-2, 2), size);
    ring += spot_luma(p + vec2<i32>(2, 2), size);
    let high = abs(spot_luma(p, size) - ring / 8.0);
    let v = smoothstep(in.spots * 0.5, in.spots, high);
    return vec4<f32>(vec3<f32>(v), 1.0);
}
