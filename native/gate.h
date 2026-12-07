// Closes the microphone when RNNoise hears no voice: what is left of keyboard clicks, doors and
// hiss goes with it. src/audio/engine.rs does the same for the virtual cable: keep in step.
#pragma once
#include <string.h>

struct VoiceGate {
  float gain = 0;           // closed until a voice comes
  int hold = 0;             // frames of 10 ms it stays open after the last voiced one
  int row = 0;              // voiced frames in a row
  float late[480] = {0};    // the frame before: the gate opens ahead of the word

  // `probability` is what rnnoise_process_frame returned for this 480-sample frame. A click can
  // pass for a voice during one frame, not three; once open, a lesser doubt keeps it open.
  // Leaves in `frame` the previous one, gated.
  void run(float* frame, float probability) {
    row = probability >= 0.9f ? row + 1 : 0;
    if (row >= 3 || (hold > 0 && probability >= 0.6f)) hold = 30; // 300 ms: between two words
    else if (hold > 0) hold--;
    float target = hold > 0 ? 1.f : 0.f;
    float step = target > gain ? 1.f / 96.f : 1.f / 2400.f; // opens in 2 ms, closes in 50 ms
    for (int i = 0; i < 480; i++) {
      gain += (target - gain) * step;
      float x = late[i];
      late[i] = frame[i];
      frame[i] = x * gain;
    }
  }
};
