-- A source's converted text (markdown), page by page: what the viewer shows,
-- what "Edit" turns into a note, and what the search chunks are cut from.
-- Before this the text was rebuilt from the chunks, which split long
-- paragraphs and tables. `page` is NULL for formats without pages; `seq`
-- orders the rows. `read_by` is 'text' or 'vision', as on chunks.
CREATE TABLE source_pages (
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    seq       INTEGER NOT NULL,
    page      INTEGER,
    text      TEXT NOT NULL,
    read_by   TEXT NOT NULL DEFAULT 'text',
    -- The page number printed on the page ("402"), when the import read it.
    label     TEXT,
    PRIMARY KEY (source_id, seq)
);

-- Which converter produced a source's text, so an improved converter can
-- re-read sources whose original Bacon kept. NULL = before this column.
ALTER TABLE sources ADD COLUMN extractor TEXT;
