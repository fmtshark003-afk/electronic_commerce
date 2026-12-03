ALTER TABLE media_assets
ADD COLUMN integrity_status TEXT NOT NULL DEFAULT 'verified'
CHECK(integrity_status IN ('verified', 'missing', 'corrupt'));

CREATE INDEX IF NOT EXISTS idx_media_assets_integrity
ON media_assets(platform, integrity_status, created_at);

ALTER TABLE media_assets
ADD COLUMN integrity_checked_at TEXT;

