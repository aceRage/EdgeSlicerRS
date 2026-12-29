'use strict';

// The camera of a printer that sends H.264 (ULTRANET_BRIDGE.md section
// 15.1), decoded by the web view itself (WebCodecs) and drawn on a canvas.
// The pictures come as the printer coded them, each with its time; they are
// shown at that pace a moment after they came, and a page that fell behind
// goes on from the newest.

// The profiles these printers' cameras are known to send.
const H264 = ['avc1.640028', 'avc1.4d0028', 'avc1.42e01f'];

// How long after it came the first picture is shown (ms), so that what
// comes in bursts plays evenly; and the most decoded pictures held, which
// are few in a web view's decoder.
const LAG = 200;
const HELD = 8;

async function canPlayH264() {
  if (typeof VideoDecoder !== 'function') return false;
  try {
    const answers = await Promise.all(H264.map((codec) => VideoDecoder.isConfigSupported({ codec, optimizeForLatency: true })));
    return answers.some((answer) => answer.supported);
  } catch {
    return false;
  }
}

const bytes = (base64) => Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));

class CameraVideo {
  // `shown` is called with each picture drawn.
  constructor(canvas, shown) {
    this.canvas = canvas;
    this.context = canvas.getContext('2d');
    this.shown = shown;
    // The last picture fed (`after` of the next fetch).
    this.seq = null;
    this.decoder = null;
    this.codec = '';
    // Failures since a picture was last drawn.
    this.failures = 0;
    this.error = null;
    // Decoded, not drawn yet; and what turns their time into the page's.
    this.held = [];
    this.shift = null;
    this.drawing = 0;
  }

  // Throws once the web view has failed to decode it again and again.
  feed(units) {
    if (this.error) {
      this.error = null;
      this.failures += 1;
      this.reset();
      // From the last key picture again.
      this.seq = null;
      if (this.failures > 2) throw new Error(t('The camera\'s video could not be decoded.'));
      return;
    }
    for (const unit of units) {
      if (unit.key && (!this.decoder || unit.codec !== this.codec)) this.open(unit.codec);
      this.seq = unit.seq;
      if (!this.decoder) continue;
      try {
        // Without a `description` the data is Annex B, as it comes.
        this.decoder.decode(new EncodedVideoChunk({ type: unit.key ? 'key' : 'delta', timestamp: unit.time, data: bytes(unit.h264) }));
      } catch (error) {
        this.error = error;
        return;
      }
    }
  }

  open(codec) {
    this.reset();
    this.codec = codec;
    const decoder = new VideoDecoder({
      output: (frame) => {
        if (decoder === this.decoder) this.hold(frame);
        else frame.close();
      },
      error: (error) => { if (decoder === this.decoder) this.error = error; },
    });
    this.decoder = decoder;
    decoder.configure({ codec, optimizeForLatency: true });
  }

  hold(frame) {
    const now = performance.now();
    const time = frame.timestamp / 1000;
    // The first, or a clock that jumped (connected again, a page held up).
    if (this.shift === null || Math.abs(time + this.shift - now) > LAG * 3) this.shift = now + LAG - time;
    this.held.push({ frame, at: time + this.shift });
    while (this.held.length > HELD) this.draw(this.held.shift().frame);
    if (!this.drawing) this.drawing = requestAnimationFrame(() => this.step());
  }

  step() {
    this.drawing = 0;
    const now = performance.now();
    let due = null;
    while (this.held.length && this.held[0].at <= now) {
      if (due) due.close();
      due = this.held.shift().frame;
    }
    if (due) this.draw(due);
    if (this.held.length) this.drawing = requestAnimationFrame(() => this.step());
  }

  draw(frame) {
    const { canvas } = this;
    if (canvas.width !== frame.displayWidth || canvas.height !== frame.displayHeight) {
      canvas.width = frame.displayWidth;
      canvas.height = frame.displayHeight;
    }
    this.context.drawImage(frame, 0, 0, canvas.width, canvas.height);
    frame.close();
    this.failures = 0;
    this.shown();
  }

  reset() {
    const { decoder } = this;
    this.decoder = null;
    if (decoder && decoder.state !== 'closed') decoder.close();
    for (const { frame } of this.held) frame.close();
    this.held = [];
    this.shift = null;
  }

  close() {
    cancelAnimationFrame(this.drawing);
    this.drawing = 0;
    this.reset();
  }
}
