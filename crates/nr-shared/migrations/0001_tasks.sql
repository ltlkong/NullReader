-- nullreader durable state: the tasks.
--
-- Valkey holds everything that changes while a task runs (plan, progress,
-- step outcomes), plus the learning data, the session pool, the site
-- templates and the proxy pool. A task causes exactly two writes here, both
-- the planner's: one when it is created, one when it ends (its Valkey data
-- copied in with the final status); the worker's sweep ends a task a crash
-- left with the same write. Results are kept `results.keep_days` after
-- their task finished: the worker removes the task's row and its files
-- then, oldest first, a parent's children with it.

-- Every date and time is stored and read back in UTC: all time columns are
-- `timestamptz`, and sessions on this database default to the UTC zone.
-- Every time is written by the service that writes the row, read from its
-- clock (the task's creation, its end), never Postgres' own `now()`.
DO $$ BEGIN
    EXECUTE format('ALTER DATABASE %I SET timezone TO %L', current_database(), 'UTC');
END $$;
SET timezone TO 'UTC';

CREATE TYPE task_status AS ENUM ('todo', 'success', 'failed');

-- A scrape, or a layer above scrape: a crawl, a map, a search or a batch,
-- whose pages (its children, each a scrape) name it (`parent_id`); or the
-- parse of an uploaded file, which has no address.
CREATE TYPE task_type AS ENUM ('scrape', 'crawl', 'map', 'search', 'batch', 'parse');

CREATE TABLE tasks (
    id              uuid PRIMARY KEY,       -- UUID v7: ordered by when it was made
    status          task_status NOT NULL DEFAULT 'todo',
    task_type       task_type NOT NULL,
    request         jsonb NOT NULL,         -- TaskSpec, written at creation
    -- A crawl's, a map's, a search's or a batch's child names its parent, removed with
    -- it, never alone.
    parent_id       uuid REFERENCES tasks (id) ON DELETE CASCADE,
    -- When the task ends at the latest; the sweep reads it.
    deadline_at     timestamptz NOT NULL,
    created_at      timestamptz NOT NULL,
    -- Everything below is copied from the task's Valkey data when it ends.
    plan            jsonb,
    attempts        jsonb,                  -- outcome of every executed step
    -- The steps given up without an outcome (no scraper took them before
    -- the task's end, or the one that held them never reported), each with
    -- the failure it was given up with.
    given_up        jsonb,
    -- The record of each parse the winning step set (the formats it made
    -- and their artifacts, its time, or its failure).
    parses          jsonb,
    artifacts       jsonb NOT NULL DEFAULT '[]'::jsonb,  -- storage key + staging store per format
    -- The formats asked for that cannot be made of the kind that came,
    -- each with why.
    not_made        jsonb,
    -- A finished crawl's pages, in the order they ended: each its child's
    -- id, its address as asked and as it replied, and its artifacts.
    pages           jsonb,
    -- A finished batch's addresses, in its request's order: each its
    -- child's id and, for a child that ended before the batch, its result.
    results         jsonb,
    error           jsonb,
    -- Why a failed task ended (`TaskEnd`): its failure (`error`) says what
    -- happened, this why the task ended with it.
    ended           jsonb,
    kind            text,                   -- scraper kind of the winning step
    total_ms        bigint,
    finished_at     timestamptz,
    -- The page a successful scrape delivered, which a later scrape may be
    -- served from instead of fetching it again (cache.md). A task whose own
    -- step fetched it holds its key (`tasks::cache_key`: the URL as cleaned,
    -- the country and the actions) and what that step holds (its artifacts'
    -- formats, and `document:<kind>` for the document it stored for its
    -- parses); one served from a stored page names the task it was served
    -- from instead, and holds no key.
    cache_key       text,
    cache_holds     text[],
    -- The step whose page it delivered: its own winner, or the step of the
    -- task `served_from` names; and when that step fetched it.
    page_step       smallint,
    fetched_at      timestamptz,
    served_from     uuid,
    -- A finished task holds when it finished; an open one holds none.
    CONSTRAINT tasks_finished_at CHECK ((status = 'todo') = (finished_at IS NULL)),
    -- A failed task holds why it ended; no other does.
    CONSTRAINT tasks_ended CHECK ((status = 'failed') = (ended IS NOT NULL))
);

-- The sweep reads the earliest deadline of a task still `todo`.
CREATE INDEX tasks_open_idx ON tasks (deadline_at) WHERE status = 'todo';

-- Retention reads the tasks finished longest ago that are no child (a
-- child goes with its parent), and removes a parent's children with it.
CREATE INDEX tasks_finished_idx ON tasks (finished_at)
    WHERE status <> 'todo' AND parent_id IS NULL;
CREATE INDEX tasks_parent_idx ON tasks (parent_id) WHERE parent_id IS NOT NULL;

-- A scrape served from a stored page reads the pages of its key, newest
-- first; retention keeps a task's files while a kept row was served from it.
CREATE INDEX tasks_cache_idx ON tasks (cache_key, fetched_at DESC)
    WHERE cache_key IS NOT NULL;
CREATE INDEX tasks_served_from_idx ON tasks (served_from)
    WHERE served_from IS NOT NULL;

-- State machine: todo -> success | failed, exactly once. A finished task can
-- never be written again. The finishing write already filters on
-- status = 'todo'; this trigger makes the rule impossible to bypass.
CREATE FUNCTION tasks_guard_transition() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.status <> 'todo' THEN
        RAISE EXCEPTION 'task % is % and can no longer be modified', OLD.id, OLD.status
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER tasks_state_machine BEFORE UPDATE ON tasks
    FOR EACH ROW EXECUTE FUNCTION tasks_guard_transition();
