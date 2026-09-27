-- roadmap_131 C8: 사진 정보(제목·설명·저작권·키워드). 행이 있는 사진만 XMP dc:를 소유한다.
-- 키워드는 줄바꿈으로 잇는다(키워드 자체에는 줄바꿈이 없다). 다시 실행해도 안전하다.
CREATE TABLE IF NOT EXISTS photo_info (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    title TEXT NOT NULL DEFAULT '' CHECK(length(title) <= 2000),
    caption TEXT NOT NULL DEFAULT '' CHECK(length(caption) <= 2000),
    copyright TEXT NOT NULL DEFAULT '' CHECK(length(copyright) <= 2000),
    keywords TEXT NOT NULL DEFAULT '' CHECK(length(keywords) <= 20400)
) STRICT, WITHOUT ROWID;
