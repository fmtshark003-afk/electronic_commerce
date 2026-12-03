ALTER TABLE taobao_review_media
    ADD COLUMN rights_confirmed INTEGER NOT NULL DEFAULT 0
        CHECK(rights_confirmed IN (0, 1));

ALTER TABLE taobao_review_media
    ADD COLUMN rights_confirmed_at TEXT;
