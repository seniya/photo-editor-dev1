# sRGB 출력 프로파일

`srgb.icc`는 Linux Little CMS 2의 `cmsCreate_sRGBProfile()`과 `cmsSaveProfileToFile()`로
2026-09-10 생성한 표준 sRGB matrix/TRC 프로파일이다. 시스템의 외부 프로파일을 복사하지 않았다.
파일의 ICC copyright 태그는 `No copyright, use freely`다. Little CMS는 생성 시에만 사용했으며
제품 링크/런타임 의존성은 아니다. 출력 색은 D65 sRGB, ICC PCS는 D50이며 프로파일이 변환을 표현한다.
프로파일을 실행 시 재생성하지 않으므로 시간 헤더 때문에 TIFF 재현 바이트가 바뀌지 않는다.
