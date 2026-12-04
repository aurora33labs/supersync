-- A new address waits here until its owner opens the link sent to it; the verified one keeps
-- working (sign-in, password resets) in the meantime.
ALTER TABLE users ADD COLUMN pending_email TEXT;
