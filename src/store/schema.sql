create table if not exists settings (
  key text primary key,
  value any not null
) strict, without rowid;

-- A thread somebody started, with the helpers that worked for it
create table if not exists pieces (
  root text primary key,
  title text not null,
  project text not null,
  agent text not null,
  ticket text,
  vendor text not null default 'codex'
) strict, without rowid;

-- How far each thread was reviewed
create table if not exists progress (
  thread text primary key,
  through integer not null
) strict, without rowid;

create table if not exists reviews (
  id integer primary key,
  piece text not null references pieces (root),
  at integer not null,
  vendor text not null,
  outcome text not null
) strict;
create index if not exists reviews_of_piece on reviews (piece);

-- Everything the first reader found, to see later what the judge left out
create table if not exists raw_decisions (
  id integer primary key,
  review integer not null references reviews (id),
  text text not null
) strict;
create index if not exists raw_decisions_of_review on raw_decisions (review);

create table if not exists decisions (
  id integer primary key,
  review integer not null references reviews (id),
  piece text not null references pieces (root),
  at integer not null,
  line text not null,
  detail text not null,
  topic text not null,
  kind text not null,
  settled text not null,
  state text not null,
  score integer not null,
  verdict text,
  note text,
  decided_at integer
) strict;
create index if not exists decisions_of_piece on decisions (piece);
create index if not exists open_decisions on decisions (score) where verdict is null;
