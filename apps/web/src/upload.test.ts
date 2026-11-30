// @vitest-environment node
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CHUNK_SIZE, Upload, UploadPaused, sha256 } from './upload';

/** In-memory stand-in for the upload endpoints, enforcing Upload-Offset like the server. */
function fakeServer(opts: { failFirstPatch?: boolean } = {}) {
  const state = { offset: 0, size: 0, sha: '', finished: false, cancelled: false, created: 0, patches: [] as number[], failed: false };
  const fetchMock = vi.fn(async (url: string, init: RequestInit) => {
    const headers = init.headers as Record<string, string>;
    expect(headers['X-SuperSync-Web']).toBe('1');
    const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
    const status = () => json({ id: 'up1', offset: state.offset, size: state.size, complete: state.finished });
    if (init.method === 'POST' && url.endsWith('/uploads')) {
      const body = JSON.parse(init.body as string);
      expect(body.sha256).toBe('');
      state.created++;
      state.size = body.size;
      return status();
    }
    if (url.endsWith('/uploads/up1') && state.cancelled) return json({ code: 'not_found', message: 'gone' }, 404);
    if (init.method === 'GET' && url.endsWith('/uploads/up1')) return status();
    if (init.method === 'DELETE' && url.endsWith('/uploads/up1')) {
      state.cancelled = true;
      return new Response(null, { status: 204 });
    }
    if (init.method === 'PATCH') {
      const offset = Number(headers['Upload-Offset']);
      if (offset !== state.offset) return json({ code: 'conflict', message: 'offset' }, 409);
      const length = (init.body as Blob).size;
      expect(length).toBeLessThanOrEqual(CHUNK_SIZE);
      state.patches.push(length);
      state.offset += length;
      if (opts.failFirstPatch && !state.failed) {
        // The chunk landed, but the response was lost.
        state.failed = true;
        throw new TypeError('network');
      }
      return status();
    }
    if (init.method === 'POST' && url.endsWith('/finish')) {
      state.sha = JSON.parse(init.body as string).sha256;
      state.finished = true;
      return status();
    }
    throw new Error(`unexpected ${init.method} ${url}`);
  });
  vi.stubGlobal('fetch', fetchMock);
  return state;
}

const file = (size: number) => new File([new Uint8Array(size).map((_, i) => i % 251)], 'data.bin');

/** A localStorage that survives "reloads" (new Upload objects) within one test. */
function memoryStorage() {
  const data = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => void data.set(k, v),
    removeItem: (k: string) => void data.delete(k),
  });
  return data;
}

afterEach(() => vi.unstubAllGlobals());

describe('sha256', () => {
  it('matches a one-shot hash across chunk boundaries', async () => {
    const f = file(CHUNK_SIZE + 123);
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', await f.arrayBuffer()));
    const expected = Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('');
    expect(await sha256(f)).toBe(expected);
  });
});

describe('Upload', () => {
  it('sends full 8 MiB chunks and finishes', async () => {
    const server = fakeServer();
    const f = file(2 * CHUNK_SIZE + 5);
    const id = await new Upload('p1', f, () => {}).start();
    expect(id).toBe('up1');
    expect(server.patches).toEqual([CHUNK_SIZE, CHUNK_SIZE, 5]);
    expect(server.finished).toBe(true);
    expect(server.sha).toBe(await sha256(f));
  });

  it('pauses and resumes from the server offset', async () => {
    const server = fakeServer();
    let pausedOnce = false;
    const upload: Upload = new Upload('p1', file(2 * CHUNK_SIZE), (u) => {
      if (!pausedOnce && u.progress.phase === 'uploading' && u.progress.done === CHUNK_SIZE) {
        pausedOnce = true;
        upload.pause();
      }
    });
    await expect(upload.start()).rejects.toBeInstanceOf(UploadPaused);
    expect(upload.progress.phase).toBe('paused');
    expect(server.offset).toBe(CHUNK_SIZE);
    await upload.start();
    expect(server.patches).toEqual([CHUNK_SIZE, CHUNK_SIZE]);
    expect(upload.progress.phase).toBe('done');
  });

  it('trusts the server offset after a lost response instead of resending', async () => {
    const server = fakeServer({ failFirstPatch: true });
    await new Upload('p1', file(CHUNK_SIZE + 10), () => {}).start();
    expect(server.patches).toEqual([CHUNK_SIZE, 10]);
    expect(server.finished).toBe(true);
  });
});

describe('Upload across visits', () => {
  it('resumes an interrupted upload when the same file is chosen again', async () => {
    const server = fakeServer();
    const storage = memoryStorage();
    const f = file(2 * CHUNK_SIZE + 7);
    const first: Upload = new Upload('p1', f, (u) => u.progress.phase === 'uploading' && u.progress.done === CHUNK_SIZE && first.pause());
    await expect(first.start()).rejects.toBeInstanceOf(UploadPaused);
    expect(storage.size).toBe(1);
    // A reload: a new Upload for the same file continues on the server's upload.
    const again = new Upload('p1', f, () => {});
    await again.start();
    expect(again.resumed).toBe(true);
    expect(server.created).toBe(1);
    expect(server.patches).toEqual([CHUNK_SIZE, CHUNK_SIZE, 7]);
    expect(server.sha).toBe(await sha256(f));
    expect(storage.size).toBe(0);
  });

  it('discarding frees the upload on the server', async () => {
    const server = fakeServer();
    memoryStorage();
    const f = file(CHUNK_SIZE + 1);
    const upload: Upload = new Upload('p1', f, (u) => u.progress.phase === 'uploading' && u.progress.done === CHUNK_SIZE && upload.pause());
    await expect(upload.start()).rejects.toBeInstanceOf(UploadPaused);
    await upload.discard();
    expect(server.cancelled).toBe(true);
  });
});
