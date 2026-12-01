-- Contribution days move from UTC to the author's own day: re-index everything at startup.
DELETE FROM contributions;
UPDATE repositories SET activity_indexed = false;
