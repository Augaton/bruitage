// Closes the microphone when RNNoise hears no voice: what is left of keyboard clicks, doors and
// hiss goes with it. src/audio/engine.rs does the same for the virtual cable: keep in step.
#pragma once

struct VoiceGate {
  static const int kLate = 4; // frames of 10 ms held back: the gate opens ahead of the word

  float gain = 0; // closed until a voice comes
  int hold = 0;   // frames it stays open after the last voiced one
  int row = 0;    // voiced frames in a row
  int at = 0;     // the oldest frame held
  float late[kLate][480] = {{0}};

  // `probability` is what rnnoise_process_frame returned for this 480-sample frame. A click can
  // pass for a voice during one frame, not three; once open, a lesser doubt keeps it open. Not
  // `strict`, that lesser doubt is enough to open it. Leaves in `frame` the one given kLate calls
  // ago, gated.
  void run(float* frame, float probability, bool strict) {
    row = probability >= (strict ? 0.9f : 0.6f) ? row + 1 : 0;
    if (row >= (strict ? 3 : 1) || (hold > 0 && probability >= 0.6f)) hold = 30; // between words
    else if (hold > 0) hold--;
    float target = hold > 0 ? 1.f : 0.f;
    float step = target > gain ? 1.f / 96.f : 1.f / 2400.f; // opens in 2 ms, closes in 50 ms
    for (int i = 0; i < 480; i++) {
      gain += (target - gain) * step;
      float x = late[at][i];
      late[at][i] = frame[i];
      frame[i] = x * gain;
    }
    at = (at + 1) % kLate;
    if (target == 0.f && gain < 1e-4f) gain = 0; // not down into denormals, slow to compute
  }
};
