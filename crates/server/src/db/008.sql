-- Whoever someone ignores, whatever they are to each other besides: kind 0 when nothing.
ALTER TABLE relationships ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0;
