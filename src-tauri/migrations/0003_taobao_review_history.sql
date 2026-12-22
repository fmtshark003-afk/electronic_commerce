CREATE TABLE IF NOT EXISTS taobao_review_queries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_item_id INTEGER NOT NULL REFERENCES source_items(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK(status IN ('success', 'empty', 'failed')),
    returned_count INTEGER NOT NULL DEFAULT 0 CHECK(returned_count >= 0),
    inserted_count INTEGER NOT NULL DEFAULT 0 CHECK(inserted_count >= 0),
    error_message TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_taobao_review_queries_item_created
    ON taobao_review_queries(source_item_id, created_at DESC);

CREATE TABLE IF NOT EXISTS taobao_reviews (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_item_id INTEGER NOT NULL REFERENCES source_items(id) ON DELETE CASCADE,
    review_fingerprint TEXT NOT NULL,
    user_nick TEXT,
    sku_text TEXT,
    review_word_content TEXT,
    review_date TEXT,
    raw_json TEXT NOT NULL,
    first_seen_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_seen_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(source_item_id, review_fingerprint)
);

CREATE INDEX IF NOT EXISTS idx_taobao_reviews_item_last_seen
    ON taobao_reviews(source_item_id, last_seen_at DESC);

CREATE TABLE IF NOT EXISTS taobao_review_media (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    review_id INTEGER NOT NULL REFERENCES taobao_reviews(id) ON DELETE CASCADE,
    media_role TEXT NOT NULL CHECK(media_role IN (
            'review_image', 'append_image', 'review_video', 'append_video',
            'review_video_cover', 'append_video_cover'
        )),
    media_kind TEXT NOT NULL CHECK(media_kind IN ('image', 'video')),
    source_url TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK(status IN ('pending', 'downloading', 'saved', 'failed', 'blocked')),
    media_asset_id INTEGER REFERENCES media_assets(id) ON DELETE SET NULL,
    error_code TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(review_id, media_role, source_url)
);

CREATE INDEX IF NOT EXISTS idx_taobao_review_media_status
    ON taobao_review_media(status, created_at);
