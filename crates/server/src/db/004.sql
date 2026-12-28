-- The space taken is added up at each upload, each file once however many messages
-- share it: from the indexes alone, without reading the rows or the pictures.
DROP INDEX attachments_blob;
CREATE INDEX attachments_blob ON attachments(blob, size);
DROP INDEX attachments_user;
CREATE INDEX attachments_user ON attachments(user_id, blob, size);
CREATE INDEX images_size ON images(length(data));
