ALTER TABLE guild_settings ADD COLUMN playbook TEXT;
ALTER TABLE guild_settings ADD COLUMN latest_releases TEXT;

CREATE TABLE support_threads (
    thread_id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    conversation_id INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    state TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX support_threads_user ON support_threads (user_id, updated_at);
CREATE INDEX support_threads_conversation ON support_threads (conversation_id);

CREATE TABLE support_failures (
    rule TEXT NOT NULL,
    user_id INTEGER NOT NULL,
    thread_id INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (rule, user_id)
);
