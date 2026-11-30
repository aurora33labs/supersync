import { createSHA256, type IHasher } from 'hash-wasm';
import { ApiError, api } from './api';
import { prefs } from './store';
import type { UploadStatus } from './types';

/** Must match supersync_core::CHUNK_SIZE. */
export const CHUNK_SIZE = 8 * 1024 * 1024;
const RETRIES = 3;

export type UploadPhase = 'hashing' | 'uploading' | 'paused' | 'done' | 'error';
export interface UploadProgress {
  phase: UploadPhase;
  /** Bytes hashed or uploaded so far, depending on phase. */
  done: number;
  total: number;
}

/** Streaming SHA-256 so large files are never held in memory at once. */
export async function sha256(file: Blob, onProgress?: (done: number) => void): Promise<string> {
  const hasher = await createSHA256();
  hasher.init();
  for (let offset = 0; offset < file.size; offset += CHUNK_SIZE) {
    const chunk = new Uint8Array(await file.slice(offset, offset + CHUNK_SIZE).arrayBuffer());
    hasher.update(chunk);
    onProgress?.(Math.min(offset + CHUNK_SIZE, file.size));
  }
  return hasher.digest('hex');
}

export function mediaType(file: File): string {
  if (file.type) return file.type.slice(0, 128);
  const ext = file.name.split('.').pop()?.toLowerCase();
  return ({ png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp' } as Record<string, string>)[ext ?? ''] ?? 'application/octet-stream';
}

/** Where an unfinished upload of this exact file lives, so choosing it again after a reload resumes. */
const resumeKey = (project: string, file: File) => `upload:${project}:${file.size}:${file.lastModified}:${file.name}`;

/**
 * Resumable upload of one file. Bytes are hashed as they are confirmed by the server, so sending
 * starts at once and the SHA-256 goes with `finish`. Pausing aborts the in-flight chunk; calling
 * `start()` again asks the server for the confirmed offset and continues from there.
 */
export class Upload {
  id: string | null = null;
  progress: UploadProgress;
  /** True when this file continues an upload interrupted earlier (another visit or a reload). */
  resumed = false;
  private controller: AbortController | null = null;
  private paused = false;
  private hasher: IHasher | null = null;
  private hashed = 0;

  constructor(
    public project: string,
    public file: File,
    private onChange: (u: Upload) => void,
  ) {
    this.progress = { phase: 'uploading', done: 0, total: file.size };
  }

  private set(phase: UploadPhase, done: number) {
    this.progress = { phase, done, total: this.file.size };
    this.onChange(this);
  }

  pause() {
    this.paused = true;
    this.controller?.abort();
  }

  /** Stops the upload and frees what the server already received. */
  async discard() {
    this.pause();
    prefs.remove(resumeKey(this.project, this.file));
    if (this.id) await api.cancelUpload(this.id).catch(() => {});
  }

  /** Resolves with the upload id once the server confirms the complete, verified file. */
  async start(): Promise<string> {
    this.paused = false;
    try {
      if (!this.hasher) {
        this.hasher = await createSHA256();
        this.hasher.init();
        this.hashed = 0;
      }
      let status = await this.existing();
      if (!status) {
        status = await api.createUpload(this.project, { name: this.file.name, size: this.file.size, sha256: '', media_type: mediaType(this.file) });
        this.id = status.id;
        prefs.set(resumeKey(this.project, this.file), status.id);
      }
      let offset = status.offset;
      // Bytes the server got on an earlier visit still count towards the hash.
      if (this.hashed < offset) {
        this.set('hashing', this.hashed);
        await this.hashUpTo(offset, (done) => this.set('hashing', done));
      }
      this.set('uploading', offset);
      while (offset < this.file.size) {
        if (this.paused) return this.stop(offset);
        offset = await this.sendChunk(offset);
        await this.hashUpTo(offset);
        this.set('uploading', offset);
      }
      if (!status.complete) await api.finishUpload(this.id!, this.hasher.digest('hex'));
      prefs.remove(resumeKey(this.project, this.file));
      this.set('done', this.file.size);
      return this.id!;
    } catch (error) {
      if (this.paused) return this.stop(this.progress.done);
      this.set('error', this.progress.done);
      throw error;
    }
  }

  /** The upload to continue: this one after a pause, or one left from an earlier visit. */
  private async existing(): Promise<UploadStatus | null> {
    const remembered = prefs.get(resumeKey(this.project, this.file));
    const id = this.id ?? remembered;
    if (!id) return null;
    try {
      const status = await api.uploadStatus(id);
      if (status.size !== this.file.size) throw new ApiError(404, 'not_found', 'different file');
      this.id = id;
      if (!this.resumed && id === remembered && status.offset > 0 && this.hashed === 0) this.resumed = true;
      return status;
    } catch (e) {
      if (!(e instanceof ApiError) || e.status !== 404) throw e;
      prefs.remove(resumeKey(this.project, this.file));
      this.id = null;
      return null;
    }
  }

  private async hashUpTo(target: number, onProgress?: (done: number) => void) {
    while (this.hashed < target) {
      const end = Math.min(target, this.hashed + CHUNK_SIZE);
      this.hasher!.update(new Uint8Array(await this.file.slice(this.hashed, end).arrayBuffer()));
      this.hashed = end;
      onProgress?.(end);
    }
  }

  private stop(done: number): never {
    this.set('paused', done);
    throw new UploadPaused();
  }

  private async sendChunk(offset: number): Promise<number> {
    const chunk = this.file.slice(offset, offset + CHUNK_SIZE);
    for (let attempt = 1; ; attempt++) {
      this.controller = new AbortController();
      try {
        const status = await api.uploadChunk(this.id!, offset, chunk, this.controller.signal);
        return status.offset;
      } catch (error) {
        if (this.paused || attempt >= RETRIES) throw error;
        // The chunk may have landed before the connection failed; trust the server's offset.
        const status = await api.uploadStatus(this.id!).catch(() => null);
        if (status && status.offset > offset) return status.offset;
        await new Promise((r) => setTimeout(r, 1000 * attempt));
      }
    }
  }
}

export class UploadPaused extends Error {
  constructor() {
    super('Upload paused');
  }
}
