// Interface sound cues, same 13 wav files the Electron app shipped.

const CUES = [
  'alarm',
  'denied',
  'error',
  'expand',
  'folder',
  'granted',
  'info',
  'keyboard',
  'panels',
  'scan',
  'stdin',
  'stdout',
  'theme',
] as const;

export type Cue = (typeof CUES)[number];

export class AudioCues {
  private enabled = true;
  private cache = new Map<string, HTMLAudioElement>();

  constructor(private readonly base = 'assets/audio') {
    // Touch instantiation on the first gesture; browsers block autoplay.
    for (const cue of CUES) this.cache.set(cue, new Audio(`${this.base}/${cue}.wav`));
  }

  setEnabled(enabled: boolean): void {
    this.enabled = enabled;
  }

  play(cue: Cue): void {
    if (!this.enabled) return;
    const sample = this.cache.get(cue);
    if (!sample) return;
    sample.volume = 0.35;
    sample.currentTime = 0;
    void sample.play().catch(() => {
      // Autoplay policy before the first user gesture; not an error.
    });
  }
}

export const audio = new AudioCues();
