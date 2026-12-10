ALTER TABLE media_assets
ADD COLUMN integrity_status TEXT NOT NULL DEFAULT 'pending'
CHECK(integrity_status IN ('pending', 'verified', 'missing', 'corrupt'));

CREATE INDEX IF NOT EXISTS idx_media_assets_integrity
ON media_assets(platform, integrity_status, created_at);

ALTER TABLE media_assets
ADD COLUMN integrity_checked_at TEXT;

