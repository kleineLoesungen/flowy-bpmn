-- The language a person picked for flowy's fixed texts (issue #78); NULL
-- follows the browser. Kept here so texts made on the server, such as push
-- messages and mails, come in the language of whom they go to.
ALTER TABLE users ADD COLUMN language text CHECK (language IN ('de', 'en'));
