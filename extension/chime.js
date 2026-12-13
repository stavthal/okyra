// The chime okyra plays when it starts waiting for you, if turned on in
// the options. Made with Web Audio, so there is no sound file. The service
// worker cannot play sound, so offscreen.html plays it; the options page
// plays it too, to try it.

export function chime(AudioContextImpl = globalThis.AudioContext) {
  const context = new AudioContextImpl();
  const start = context.currentTime + 0.02;
  for (const [frequency, at] of [
    [660, 0],
    [880, 0.16],
  ]) {
    const tone = context.createOscillator();
    const volume = context.createGain();
    tone.type = "sine";
    tone.frequency.value = frequency;
    volume.gain.setValueAtTime(0.0001, start + at);
    volume.gain.exponentialRampToValueAtTime(0.2, start + at + 0.02);
    volume.gain.exponentialRampToValueAtTime(0.0001, start + at + 0.35);
    tone.connect(volume).connect(context.destination);
    tone.start(start + at);
    tone.stop(start + at + 0.4);
  }
  setTimeout(() => context.close(), 800);
}
