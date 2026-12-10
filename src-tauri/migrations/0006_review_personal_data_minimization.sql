-- Buyer nicknames and avatar URLs are not required for the review archive.
-- Remove them from existing records and clear the legacy dedicated column.
UPDATE taobao_reviews
SET user_nick = NULL,
    raw_json = CASE
        WHEN json_valid(raw_json)
            THEN json_remove(raw_json, '$.user_nick', '$.head_pic_url')
        ELSE '{}'
    END;
