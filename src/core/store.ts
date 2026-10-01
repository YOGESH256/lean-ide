// A ~1 KB reactive store. Signals hold values; effects rerun when the signals they read change.
// This replaces a framework. Deliberately tiny: no batching, no computed cache, no scheduler.

type Effect = () => void;

let activeEffect: Effect | null = null;

export interface Signal<T> {
  (): T;
  set(value: T): void;
  update(fn: (prev: T) => T): void;
}

export function signal<T>(initial: T): Signal<T> {
  let value = initial;
  const subs = new Set<Effect>();
  const read = (() => {
    if (activeEffect) subs.add(activeEffect);
    return value;
  }) as Signal<T>;
  read.set = (next: T) => {
    if (Object.is(next, value)) return;
    value = next;
    for (const fn of [...subs]) fn();
  };
  read.update = (fn) => read.set(fn(value));
  return read;
}

export function effect(fn: Effect): () => void {
  let disposed = false;
  const run = () => {
    if (disposed) return;
    const prev = activeEffect;
    activeEffect = run;
    try {
      fn();
    } finally {
      activeEffect = prev;
    }
  };
  run();
  return () => {
    disposed = true;
  };
}

/** Persisted signal backed by localStorage. Storage failures are swallowed: the app must work without it. */
export function persisted<T>(key: string, initial: T): Signal<T> {
  let start = initial;
  try {
    const raw = localStorage.getItem(key);
    if (raw !== null) start = JSON.parse(raw) as T;
  } catch {
    /* ignore */
  }
  const s = signal<T>(start);
  const set = s.set;
  s.set = (v: T) => {
    set(v);
    try {
      localStorage.setItem(key, JSON.stringify(v));
    } catch {
      /* ignore */
    }
  };
  s.update = (fn) => s.set(fn(s()));
  return s;
}
