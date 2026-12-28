-- =============================================================================
-- phien_en — Normalized Relational PostgreSQL Schema for Supabase
-- Naming standard: snake_case, plural table names, UUID PKs, TIMESTAMPTZ,
-- strict foreign keys (ON DELETE CASCADE), CHECK constraints, targeted indexes,
-- and Row Level Security enabled on all public tables.
-- =============================================================================

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- Helper trigger function for updated_at columns
CREATE OR REPLACE FUNCTION public.set_updated_at()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$;

-- -----------------------------------------------------------------------------
-- 1. USERS
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.users (
    id            UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    username      TEXT        NOT NULL UNIQUE CHECK (char_length(username) BETWEEN 3 AND 24),
    display_name  TEXT        NOT NULL DEFAULT '',
    password_hash TEXT        NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- -----------------------------------------------------------------------------
-- 2. VOCABULARY & SRS (decks, cards, review_logs)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.decks (
    id             UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id        UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    name           TEXT        NOT NULL,
    description    TEXT        NOT NULL DEFAULT '',
    accent_color   TEXT        NOT NULL DEFAULT 'indigo',
    category       TEXT        NOT NULL DEFAULT '',
    cefr_level     TEXT        NOT NULL DEFAULT ''
                               CHECK (cefr_level IN ('', 'A1', 'A2', 'B1', 'B2', 'C1', 'C2')),
    is_custom      BOOLEAN     NOT NULL DEFAULT FALSE,
    is_saved       BOOLEAN     NOT NULL DEFAULT FALSE,
    completed_runs INTEGER     NOT NULL DEFAULT 0 CHECK (completed_runs >= 0),
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_decks_user_id ON public.decks (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.cards (
    id                  UUID             PRIMARY KEY DEFAULT gen_random_uuid(),
    deck_id             UUID             NOT NULL REFERENCES public.decks(id) ON DELETE CASCADE,
    user_id             UUID             NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    word                TEXT             NOT NULL,
    phonetic            TEXT             NOT NULL DEFAULT '',
    part_of_speech      TEXT             NOT NULL DEFAULT '',
    meaning             TEXT             NOT NULL,
    example             TEXT             NOT NULL DEFAULT '',
    example_translation TEXT             NOT NULL DEFAULT '',
    notes               TEXT             NOT NULL DEFAULT '',
    srs_repetitions     INTEGER          NOT NULL DEFAULT 0 CHECK (srs_repetitions >= 0),
    srs_interval_days   INTEGER          NOT NULL DEFAULT 0 CHECK (srs_interval_days >= 0),
    srs_ease_factor     DOUBLE PRECISION NOT NULL DEFAULT 2.5 CHECK (srs_ease_factor >= 1.3),
    srs_due_at          TIMESTAMPTZ      NOT NULL DEFAULT NOW(),
    srs_lapses          INTEGER          NOT NULL DEFAULT 0 CHECK (srs_lapses >= 0),
    srs_status          TEXT             NOT NULL DEFAULT 'new'
                                         CHECK (srs_status IN ('new', 'learning', 'review', 'mastered')),
    created_at          TIMESTAMPTZ      NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ      NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_cards_deck_id   ON public.cards (deck_id);
CREATE INDEX IF NOT EXISTS idx_cards_user_due  ON public.cards (user_id, srs_status, srs_due_at);

CREATE TABLE IF NOT EXISTS public.review_logs (
    id                UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id           UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    card_id           UUID        NOT NULL REFERENCES public.cards(id) ON DELETE CASCADE,
    deck_id           UUID        NOT NULL REFERENCES public.decks(id) ON DELETE CASCADE,
    rating            TEXT        NOT NULL CHECK (rating IN ('again', 'hard', 'good', 'easy')),
    previous_interval INTEGER     NOT NULL DEFAULT 0 CHECK (previous_interval >= 0),
    new_interval      INTEGER     NOT NULL DEFAULT 0 CHECK (new_interval >= 0),
    reviewed_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_review_logs_user_reviewed
    ON public.review_logs (user_id, reviewed_at DESC);

-- -----------------------------------------------------------------------------
-- 3. LISTENING (listening_lessons, listening_segments)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.listening_lessons (
    id          UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    youtube_id  TEXT        NOT NULL,
    youtube_url TEXT        NOT NULL,
    title       TEXT        NOT NULL,
    channel     TEXT        NOT NULL DEFAULT '',
    cefr_level  TEXT        NOT NULL DEFAULT 'B1',
    topic       TEXT        NOT NULL DEFAULT '',
    is_custom   BOOLEAN     NOT NULL DEFAULT FALSE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_listening_lessons_user
    ON public.listening_lessons (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.listening_segments (
    lesson_id     UUID             NOT NULL REFERENCES public.listening_lessons(id) ON DELETE CASCADE,
    segment_index INTEGER          NOT NULL CHECK (segment_index >= 0),
    start_sec     DOUBLE PRECISION NOT NULL DEFAULT 0,
    end_sec       DOUBLE PRECISION NOT NULL DEFAULT 0,
    content       TEXT             NOT NULL,
    translation   TEXT             NOT NULL DEFAULT '',
    is_completed  BOOLEAN          NOT NULL DEFAULT FALSE,
    PRIMARY KEY (lesson_id, segment_index)
);

-- -----------------------------------------------------------------------------
-- 4. SPEAKING (speaking_sessions, speaking_messages)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.speaking_sessions (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    topic_name TEXT        NOT NULL,
    topic_en   TEXT        NOT NULL DEFAULT '',
    cefr_level TEXT        NOT NULL DEFAULT 'B1',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_speaking_sessions_user
    ON public.speaking_sessions (user_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS public.speaking_messages (
    id                 UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    session_id         UUID        NOT NULL REFERENCES public.speaking_sessions(id) ON DELETE CASCADE,
    turn_order         INTEGER     NOT NULL CHECK (turn_order >= 0),
    role               TEXT        NOT NULL CHECK (role IN ('teacher', 'user')),
    text_en            TEXT        NOT NULL DEFAULT '',
    text_vi            TEXT        NOT NULL DEFAULT '',
    is_natural         BOOLEAN     NOT NULL DEFAULT FALSE,
    teacher_comment_vi TEXT        NOT NULL DEFAULT '',
    corrected_sentence TEXT        NOT NULL DEFAULT '',
    corrections        JSONB       NOT NULL DEFAULT '[]'::jsonb,
    suggestions        JSONB       NOT NULL DEFAULT '[]'::jsonb,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (session_id, turn_order)
);

CREATE INDEX IF NOT EXISTS idx_speaking_messages_session
    ON public.speaking_messages (session_id, turn_order ASC);

-- -----------------------------------------------------------------------------
-- 5. WRITING (writing_lessons, writing_items)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.writing_lessons (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    topic      TEXT        NOT NULL,
    cefr_level TEXT        NOT NULL DEFAULT 'A2',
    style      TEXT        NOT NULL DEFAULT 'paragraph'
                           CHECK (style IN ('paragraph', 'dialogue')),
    is_custom  BOOLEAN     NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_writing_lessons_user
    ON public.writing_lessons (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.writing_items (
    lesson_id       UUID        NOT NULL REFERENCES public.writing_lessons(id) ON DELETE CASCADE,
    item_index      INTEGER     NOT NULL CHECK (item_index >= 0),
    speaker         TEXT        NOT NULL DEFAULT '',
    prompt_vi       TEXT        NOT NULL,
    sample_en       TEXT        NOT NULL,
    hints           JSONB       NOT NULL DEFAULT '[]'::jsonb,
    user_answer     TEXT        NOT NULL DEFAULT '',
    last_evaluation JSONB       NULL,
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (lesson_id, item_index)
);

-- -----------------------------------------------------------------------------
-- 6. READING (reading_passages, reading_paragraphs, reading_question_groups, reading_questions)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS public.reading_passages (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID        NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    title        TEXT        NOT NULL,
    subtitle     TEXT        NOT NULL DEFAULT '',
    topic        TEXT        NOT NULL DEFAULT '',
    cefr_level   TEXT        NOT NULL DEFAULT 'B1'
                             CHECK (cefr_level IN ('A2', 'B1', 'B2', 'C1', 'C2')),
    source_name  TEXT        NOT NULL DEFAULT '',
    is_submitted BOOLEAN     NOT NULL DEFAULT FALSE,
    last_score   INTEGER     NULL CHECK (last_score IS NULL OR last_score >= 0),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_reading_passages_user
    ON public.reading_passages (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.reading_paragraphs (
    passage_id      UUID    NOT NULL REFERENCES public.reading_passages(id) ON DELETE CASCADE,
    paragraph_index INTEGER NOT NULL CHECK (paragraph_index >= 0),
    content_en      TEXT    NOT NULL,
    translation_vi  TEXT    NOT NULL DEFAULT '',
    PRIMARY KEY (passage_id, paragraph_index)
);

CREATE TABLE IF NOT EXISTS public.reading_question_groups (
    id          UUID    PRIMARY KEY DEFAULT gen_random_uuid(),
    passage_id  UUID    NOT NULL REFERENCES public.reading_passages(id) ON DELETE CASCADE,
    group_order INTEGER NOT NULL CHECK (group_order >= 0),
    title       TEXT    NOT NULL,
    instruction TEXT    NOT NULL DEFAULT '',
    UNIQUE (passage_id, group_order)
);

CREATE TABLE IF NOT EXISTS public.reading_questions (
    id              UUID    PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id        UUID    NOT NULL REFERENCES public.reading_question_groups(id) ON DELETE CASCADE,
    passage_id      UUID    NOT NULL REFERENCES public.reading_passages(id) ON DELETE CASCADE,
    question_number INTEGER NOT NULL CHECK (question_number >= 1),
    question_kind   TEXT    NOT NULL CHECK (question_kind IN ('tfng', 'fill', 'select', 'mcq')),
    prompt          TEXT    NOT NULL,
    options         JSONB   NOT NULL DEFAULT '[]'::jsonb,
    correct_answer  TEXT    NOT NULL DEFAULT '',
    user_answer     TEXT    NOT NULL DEFAULT '',
    explanation     JSONB   NULL,
    UNIQUE (passage_id, question_number)
);

CREATE INDEX IF NOT EXISTS idx_reading_questions_group
    ON public.reading_questions (group_id, question_number ASC);

-- -----------------------------------------------------------------------------
-- 7. UPDATED_AT TRIGGERS
-- -----------------------------------------------------------------------------
DO $$
DECLARE
    tbl TEXT;
BEGIN
    FOREACH tbl IN ARRAY ARRAY[
        'users',
        'decks',
        'cards',
        'listening_lessons',
        'speaking_sessions',
        'writing_lessons',
        'writing_items',
        'reading_passages'
    ]
    LOOP
        EXECUTE format(
            'DROP TRIGGER IF EXISTS trg_%I_updated_at ON public.%I;
             CREATE TRIGGER trg_%I_updated_at
             BEFORE UPDATE ON public.%I
             FOR EACH ROW EXECUTE FUNCTION public.set_updated_at();',
            tbl, tbl, tbl, tbl
        );
    END LOOP;
END
$$;

-- -----------------------------------------------------------------------------
-- 8. ROW LEVEL SECURITY (Supabase Security Best Practice)
-- Blocks direct public/anon access via PostgREST while backend service role
-- (DATABASE_URL postgres user) retains full server-side access.
-- -----------------------------------------------------------------------------
ALTER TABLE public.users                   ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.decks                   ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.cards                   ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.review_logs             ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.listening_lessons       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.listening_segments      ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.speaking_sessions       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.speaking_messages       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.writing_lessons         ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.writing_items           ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.reading_passages        ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.reading_paragraphs      ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.reading_question_groups ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.reading_questions       ENABLE ROW LEVEL SECURITY;
