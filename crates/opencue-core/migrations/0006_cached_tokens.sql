-- Of a reply's input tokens, how many the provider had already read (its prompt cache).
ALTER TABLE messages ADD COLUMN cached_tokens INTEGER NOT NULL DEFAULT 0;
