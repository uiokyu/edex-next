// Rotating dot-globe, rendered from the original eDEX point cloud
// (assets/misc/grid.json: { tiles: [{ lat, lon, b: [{x,y,z}...] }] }).
//
// The Electron app dragged in a modified three.js bundle to draw this. A point
// cloud on a sphere does not need a 3D engine: rotate, project, shade by depth.

interface Tile {
  lat: number;
  lon: number;
  b: { x: number; y: number; z: number }[];
}

export class Globe {
  private points: Float32Array = new Float32Array(0);
  private pins: number[] = [];
  private marker: { lat: number; lon: number } | null = null;
  private palette: { base: [number, number, number]; marker: [number, number, number] } | null = null;
  private radius = 700;
  private angle = 0;
  private raf = 0;
  private dpr = 1;

  constructor(private readonly canvas: HTMLCanvasElement) {}

  get pointCount(): number {
    return this.points.length / 3;
  }

  /// Marks the public-IP location; drawn every frame like the other pins.
  setMarker(lat: number, lon: number): void {
    if (!Number.isFinite(lat) || !Number.isFinite(lon)) return;
    if (lat === 0 && lon === 0) return;
    this.marker = { lat, lon };
  }

  clearMarker(): void {
    this.marker = null;
  }

  async load(url = 'assets/misc/grid.json'): Promise<void> {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`globe data ${response.status}`);
    const data = (await response.json()) as { tiles: Tile[] };

    const coords: number[] = [];
    const pins: number[] = [];
    let max = 0;

    for (const tile of data.tiles) {
      for (const point of tile.b) {
        coords.push(point.x, point.y, point.z);
        max = Math.max(max, Math.abs(point.x), Math.abs(point.y), Math.abs(point.z));
      }
      const anchor = tile.b[0];
      if (anchor && pins.length < 60 * 3) pins.push(anchor.x, anchor.y, anchor.z);
    }

    // Keep the frame budget sane on big point clouds.
    const total = coords.length / 3;
    const stride = total > 14_000 ? Math.ceil(total / 14_000) : 1;
    const kept: number[] = [];
    for (let i = 0; i < total; i += stride) {
      kept.push(coords[i * 3], coords[i * 3 + 1], coords[i * 3 + 2]);
    }

    this.points = new Float32Array(kept);
    this.pins = pins;
    this.radius = max || 700;
    this.resize();
  }

  resize(): void {
    const rect = this.canvas.getBoundingClientRect();
    this.dpr = Math.min(2, window.devicePixelRatio || 1);
    this.canvas.width = Math.max(1, Math.floor(rect.width * this.dpr));
    this.canvas.height = Math.max(1, Math.floor(rect.height * this.dpr));
  }

  start(): void {
    if (this.raf !== 0) return;
    const loop = () => {
      this.angle += 0.0045;
      this.draw();
      this.raf = window.requestAnimationFrame(loop);
    };
    this.raf = window.requestAnimationFrame(loop);
  }

  stop(): void {
    if (this.raf !== 0) window.cancelAnimationFrame(this.raf);
    this.raf = 0;
  }

  /// Theme-supplied colours: the `globe` block of the original themes.
  setPalette(base: string, marker: string): void {
    this.palette = { base: parseColor(base), marker: parseColor(marker) };
  }

  private accent(): [number, number, number] {
    if (this.palette) return this.palette.base;
    const style = getComputedStyle(document.documentElement);
    const read = (name: string, fallback: number) => {
      const value = Number(style.getPropertyValue(name));
      return Number.isFinite(value) && value > 0 ? value : fallback;
    };
    return [read('--color_r', 170), read('--color_g', 207), read('--color_b', 209)];
  }

  private markerColor(): [number, number, number] {
    return this.palette ? this.palette.marker : this.accent();
  }

  private draw(): void {
    const ctx = this.canvas.getContext('2d');
    if (!ctx) return;

    const { width, height } = this.canvas;
    ctx.clearRect(0, 0, width, height);

    const [r, g, b] = this.accent();
    const cx = width / 2;
    const cy = height / 2;
    const scale = (Math.min(width, height) * 0.42) / this.radius;
    const camera = this.radius * 3;
    const cos = Math.cos(this.angle);
    const sin = Math.sin(this.angle);

    // Rim: reads as a sphere even before any dot lands on the edge.
    ctx.strokeStyle = `rgba(${r},${g},${b},0.18)`;
    ctx.lineWidth = this.dpr;
    ctx.beginPath();
    ctx.arc(cx, cy, this.radius * scale, 0, Math.PI * 2);
    ctx.stroke();

    const size = Math.max(1, 1.1 * this.dpr);
    const points = this.points;
    for (let i = 0; i < points.length; i += 3) {
      const x = points[i];
      const y = points[i + 1];
      const z = points[i + 2];

      const rx = x * cos + z * sin;
      const rz = -x * sin + z * cos;

      const depth = (rz / this.radius + 1) / 2; // 0 back .. 1 front
      const perspective = camera / (camera - rz);
      const px = cx + rx * perspective * scale;
      const py = cy - y * perspective * scale;

      ctx.fillStyle = `rgba(${r},${g},${b},${(0.08 + depth * 0.8).toFixed(3)})`;
      ctx.fillRect(px, py, size, size);
    }

    // A few glowing markers, rotating with the cloud.
    const pins = this.pins;
    for (let i = 0; i < pins.length; i += 3) {
      const x = pins[i];
      const y = pins[i + 1];
      const z = pins[i + 2];
      const rx = x * cos + z * sin;
      const rz = -x * sin + z * cos;
      if (rz < this.radius * 0.15) continue;

      const perspective = camera / (camera - rz);
      const px = cx + rx * perspective * scale;
      const py = cy - y * perspective * scale;
      const glow = Math.min(3.2, 1.6 + (rz / this.radius) * 2) * this.dpr;

      ctx.fillStyle = `rgba(${r},${g},${b},0.9)`;
      ctx.beginPath();
      ctx.arc(px, py, glow, 0, Math.PI * 2);
      ctx.fill();

      ctx.strokeStyle = `rgba(${r},${g},${b},0.25)`;
      ctx.beginPath();
      ctx.arc(px, py, glow * 2.6, 0, Math.PI * 2);
      ctx.stroke();
    }

    // Public-IP marker: brighter, with an outer ring so it reads as "you are here".
    if (this.marker) {
      const phi = (this.marker.lat * Math.PI) / 180;
      const theta = (this.marker.lon * Math.PI) / 180;
      const x = this.radius * Math.cos(phi) * Math.sin(theta);
      const y = this.radius * Math.sin(phi);
      const z = this.radius * Math.cos(phi) * Math.cos(theta);

      const rx = x * cos + z * sin;
      const rz = -x * sin + z * cos;
      if (rz > 0) {
        const [mr, mg, mb] = this.markerColor();
        const perspective = camera / (camera - rz);
        const px = cx + rx * perspective * scale;
        const py = cy - y * perspective * scale;
        const radius = 3.2 * this.dpr;

        ctx.strokeStyle = `rgba(${mr},${mg},${mb},0.35)`;
        ctx.beginPath();
        ctx.arc(px, py, radius * 3.4, 0, Math.PI * 2);
        ctx.stroke();

        ctx.fillStyle = `rgba(${mr},${mg},${mb},1)`;
        ctx.beginPath();
        ctx.arc(px, py, radius, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }
}

/** Accepts hex or rgb() colours; falls back to the CSS accent. */
function parseColor(value: string): [number, number, number] {
  const hex = value.trim().match(/^#([0-9a-f]{6})$/i);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  const rgb = value.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
  if (rgb) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
  return [170, 207, 209];
}