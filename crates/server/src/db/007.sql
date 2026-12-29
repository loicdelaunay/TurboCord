-- What a message of kind 3 tells of its call: who took part, as JSON, and when it was over.
CREATE TABLE calls (
    message_id INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
    people TEXT NOT NULL,
    ended INTEGER
);
CREATE INDEX calls_going_on ON calls(message_id) WHERE ended IS NULL;
