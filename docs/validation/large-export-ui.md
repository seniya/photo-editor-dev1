# 대형 출력·작업 공간 검증 — 로드맵 07

기준: 2026-09-06 · Linux Mint 22.3 / GTX 1070 / Vulkan · 개발 검증.
Windows/D3D12·실제 창/OS DPI·오너 workflow 판정은 별도 대기다.

## 출력 기준선과 구현

[ADR-0032](../adr/ADR-0032-출력-타일-상한과-구도-축소-결합.md)의 1024 타일과
구도/면적 평균 결합, PNG 행 스트림을 구현했다. 상한은 768MiB 그대로다.
센서+원본 RGBA+최종 RGBA+64MiB의 논리 예산이며 프로세스 전체 RSS 상한은 아니다.

보유 실제 RAW 14개 × 원본/320/1600 release 측정에서 기존에도 13개가 성공했다.
Nikon HE 3회는 디코더에서 거부되었다. 측정 스크립트가 `.gitkeep`도 3회 시도했으나
비RAW 입력 오류로서 코퍼스 집계에서 제외한다. 기존 실제 코퍼스의 메모리 거부는 없었다.

기준선 예: DJI 1600의 디코더 후 센서 39,923,712B, RGBA 79,847,424B,
기존 예상 279,465,984B, 관측 RSS 약 454.54MiB / GPU 139MiB.
Hasselblad 8272×6200은 센서 105,579,392B, RGBA 205,145,600B,
기존 예상 721,016,192B. 1600 출력의 decode 872.97ms / render 581.42ms /
축소·JPEG 318.35ms, 관측 RSS 600.17MiB / GPU 115MiB였다.

첫 새 경로 표본에서 GPU는 Bayer 25MiB, 비CFA 49MiB 수준으로 감소했다.
최종 표는 통합 시 확정한다. 첫 후측정 중 합성 검사를 동시에 실행한 구간은 비교에서
제외하고, 최종 코드에서 단독 측정한다. 관측 GPU와 RSS는 50ms+명령 지연 간격의
샘플링 하한이다. LibRaw 내부의 피크를 별도로 보장하지 않는다.

## 관련 회귀

- 기존 출력/큐/히스토그램과 새 테스트 합계 17개 통과(최초 묶음 16개 + 취소 수정 1개).
- 8방향 × 3구도 × 5축소 크기 × 3이미지 크기의 결합 변환은 기존 순차 버퍼 결과와 바이트 일치.
- 실제 DJI/Fuji X-Trans/iPhone 비CFA의 홀수 활성 원점·1031×1041에서
  1024 타일 경계를 단일 GPU 타일과 비교해 바이트 일치.
- 원본 해상도 합성 60MP는 이전 예상식 840,000,000B로 거부 대상이다. 새 경로는
  세로 방향 6000×10000 / 192×320 / 960×1600 PNG를 실제 GPU에서 통과했다.
  첫 release 3회 합산 3.00초·최대 RSS 837.89MiB. 이 수치는 실제 카메라 파일이 아니다.
- 공간 부족·부분 쓰기·공개 직전 취소·동명 경합에서 임시 파일 정리와 기존 파일 보존 확인.
  표본 행 중 취소 및 JPEG/PNG writer의 쓰기/flush 취소를 확인했다.

최초 새 테스트의 Debug 요구·BlackLevel 생성 API와 clippy 상수 assertion은 테스트 코드에서
수정했다. 압축이 잘 되는 작은 표본은 첫 쓰기로 인코딩을 끝내 취소 writer 오류가 없었다.
최종 블록 직후 취소를 flush에서도 전달하고 고주파 fixture로 보완했다. 공개 전 취소 검사는
기존에도 파일 공개를 막으며 현재도 유지한다.

## 화면 기준선

[화면 설계](../design/studio-workspace.md). 변경 전 실제 egui 도형·한글 폰트·DJI 프리뷰를
Vulkan 오프스크린으로 1440×900, 800×600 논리 크기와 1/1.5/2배로 저장했다.
`apps/studio/src/screenshot_tests.rs`의 명시 ignored 검사가 같은 fixture를 재현한다.
OS 창·네이티브 입력을 자동화한 검사가 아니며 Windows 완료로 취급하지 않는다.

## 재현

Linux 개발의 관련 검사:

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw export
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw synthetic_large_export_probe -- --ignored --nocapture
```

측정은 `target/task-timing/roadmap07/`에 보관한다. release 코퍼스는
`PHOTO_EXPORT_PROBE=파일명 PHOTO_EXPORT_EDGE=1600`을 지정해 ignored
`export_tests::large_raw_export_probe`만 별도 프로세스로 실행한다. CI는 실행하지 않는다.
