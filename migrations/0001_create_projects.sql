CREATE TABLE projects (
    slug TEXT PRIMARY KEY NOT NULL
        CHECK (length(slug) BETWEEN 1 AND 63)
        CHECK (slug NOT GLOB '*[^a-z0-9-]*')
        CHECK (slug NOT LIKE '-%')
        CHECK (slug NOT LIKE '%-'),
    display_name TEXT
        CHECK (display_name IS NULL OR length(display_name) <= 80),
    description TEXT
        CHECK (description IS NULL OR length(description) <= 500),
    created_at_unix_ms INTEGER NOT NULL CHECK (created_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK (updated_at_unix_ms >= 0)
);

CREATE INDEX projects_updated_at_idx
    ON projects (updated_at_unix_ms DESC, slug ASC);
