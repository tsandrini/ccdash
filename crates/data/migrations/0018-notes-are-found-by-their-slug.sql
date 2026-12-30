-- The search of the notes also reads their slugs: 20 of 28 searches for an exact slug had not found the note. The
-- slug is the last column, so that the others keep their numbers in `bm25` and `snippet`.

DROP TRIGGER notes_ad;
DROP TRIGGER notes_ai;
DROP TRIGGER notes_au;
DROP TABLE notes_fts;

CREATE VIRTUAL TABLE notes_fts USING fts5(
    title, summary, body, slug,
    content='notes', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body, slug)
        VALUES ('delete', old.id, old.title, old.summary, old.body, old.slug);
END;
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts (rowid, title, summary, body, slug)
        VALUES (new.id, new.title, new.summary, new.body, new.slug);
END;
CREATE TRIGGER notes_au AFTER UPDATE OF title, summary, body, slug ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body, slug)
        VALUES ('delete', old.id, old.title, old.summary, old.body, old.slug);
    INSERT INTO notes_fts (rowid, title, summary, body, slug)
        VALUES (new.id, new.title, new.summary, new.body, new.slug);
END;
INSERT INTO notes_fts (notes_fts) VALUES ('rebuild');
