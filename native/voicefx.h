#pragma once
#include <math.h>
#include <stdint.h>
#include <string.h>

enum VoiceParam : uint32_t {
  FX_PITCH,
  FX_VIBRATO_HZ,
  FX_VIBRATO,
  FX_SECOND_PITCH,
  FX_SECOND,
  FX_LOW_CUT,
  FX_HIGH_CUT,
  FX_RING_HZ,
  FX_RING,
  FX_CRUSH,
  FX_DRIVE,
  FX_DELAY,
  FX_FEEDBACK,
  FX_DELAY_MIX,
  FX_GAIN,
  FX_RESERVED,
  FX_PARAMS,
};

static const float kFxScale[FX_PARAMS] = {8, 10, 50, 8, 255, 0.1f, 0.02f, 0.5f, 255, 10, 16, 0.8f, 255, 255, 64, 1};

inline float fxFlush(float x) { return fabsf(x) < 1e-15f ? 0.f : x; }

struct PitchShifter {
  static const uint32_t kSize = 16384;

  void prepare(float rate) {
    ms_ = rate / 1000.f;
    stride_ = int(rate / 12000.f);
    if (stride_ < 1) stride_ = 1;
    clear();
  }
  void clear() {
    memset(data_, 0, sizeof data_);
    at_ = 0;
    delay_ = 8.0 * ms_;
    oldDelay_ = 0;
    fade_ = 0;
  }
  float run(float x, double ratio) {
    data_[++at_ & (kSize - 1)] = x;
    double drift = 1.0 - ratio;
    delay_ += drift;
    float out = read(delay_);
    if (fade_ > 0) {
      oldDelay_ += drift;
      out += (read(oldDelay_) - out) * fade_;
      fade_ -= 1.f / (kFadeMs * ms_);
    } else if ((ratio > 1 && delay_ < kNearMs * ms_) || (ratio < 1 && delay_ > kFarMs * ms_)) {
      oldDelay_ = delay_;
      delay_ += ratio > 1 ? bestLag(1) : -bestLag(-1);
      fade_ = 1;
    }
    return out;
  }

 private:
  static constexpr float kNearMs = 3.5f;
  static constexpr float kFarMs = 16.f;
  static constexpr float kFadeMs = 4.f;
  static constexpr float kMinLagMs = 4.f;
  static constexpr float kMaxLagMs = 12.5f;

  float sample(uint32_t back) const { return data_[(at_ - back) & (kSize - 1)]; }
  float read(double delay) const {
    uint32_t k = uint32_t(delay);
    float t = float(delay - k);
    float a = sample(k - 1), b = sample(k), c = sample(k + 1), d = sample(k + 2);
    float c1 = 0.5f * (c - a);
    float c2 = a - 2.5f * b + 2.f * c - 0.5f * d;
    float c3 = 0.5f * (d - a) + 1.5f * (b - c);
    return ((c3 * t + c2) * t + c1) * t + b;
  }
  float match(int from, int lag) const {
    float dot = 0, energy = 1e-9f;
    for (int i = -int(3 * ms_); i < int(4 * ms_); i += stride_) {
      float a = sample(uint32_t(from + i)), b = sample(uint32_t(from + lag + i));
      dot += a * b;
      energy += b * b;
    }
    return dot / sqrtf(energy);
  }
  int bestLag(int direction) const {
    int from = int(delay_), low = int(kMinLagMs * ms_), high = int(kMaxLagMs * ms_);
    int best = low;
    float score = -1e30f;
    auto consider = [&](int lag) {
      float s = match(from, direction * lag);
      if (s > score) {
        score = s;
        best = lag;
      }
    };
    for (int lag = low; lag <= high; lag += stride_) consider(lag);
    int around = best;
    for (int lag = around - stride_ + 1; lag < around + stride_; lag++)
      if (lag != around && lag >= low && lag <= high) consider(lag);
    return best;
  }

  float data_[kSize];
  uint32_t at_ = 0;
  float ms_ = 48;
  int stride_ = 4;
  double delay_ = 0, oldDelay_ = 0;
  float fade_ = 0;
};

struct Biquad {
  float b0 = 1, b1 = 0, b2 = 0, a1 = 0, a2 = 0, z1 = 0, z2 = 0;

  void set(float rate, float freq, bool highPass) {
    float w = 6.28318531f * fminf(freq, rate * 0.45f) / rate;
    float c = cosf(w), alpha = sinf(w) / 1.41421356f, a0 = 1 + alpha;
    float edge = highPass ? 1 + c : 1 - c;
    b0 = b2 = edge / 2 / a0;
    b1 = (highPass ? -edge : edge) / a0;
    a1 = -2 * c / a0;
    a2 = (1 - alpha) / a0;
  }
  void clear() { z1 = z2 = 0; }
  float run(float x) {
    float y = b0 * x + z1;
    z1 = fxFlush(b1 * x - a1 * y + z2);
    z2 = fxFlush(b2 * x - a2 * y);
    return y;
  }
};

class VoiceFx {
 public:
  static constexpr float kMaxRate = 192000.f;

  void prepare(float rate) {
    rate_ = rate;
    supported_ = rate <= kMaxRate;
    if (!supported_) return;
    first_.prepare(rate);
    second_.prepare(rate);
    style_ = wanted_ = 0;
    gain_ = 1;
    start();
  }

  bool begin(uint32_t style, const uint8_t* params) {
    if (!supported_) return false;
    wanted_ = style;
    for (uint32_t i = 0; i < FX_PARAMS; i++) target_[i] = float(params[i]) / kFxScale[i];
    if (wanted_ == style_ && style_) {
      for (uint32_t i = 0; i < FX_PARAMS; i++) now_[i] += (target_[i] - now_[i]) * 0.3f;
      tune();
    }
    return wanted_ || style_ || gain_ < 1;
  }

  float run(float x) {
    float step = 1.f / (0.005f * rate_);
    if (wanted_ != style_) {
      gain_ -= step;
      if (gain_ <= 0) {
        gain_ = 0;
        style_ = wanted_;
        start();
      }
    } else if (gain_ < 1) {
      gain_ = fminf(1.f, gain_ + step);
    }
    return (style_ ? shape(x) : x) * gain_;
  }

 private:
  static const uint32_t kEcho = 65536;

  void start() {
    first_.clear();
    second_.clear();
    memset(echo_, 0, sizeof echo_);
    echoAt_ = 0;
    ringPhase_ = vibratoPhase_ = 0;
    held_ = 0;
    holdLeft_ = 0;
    pitched_ = false;
    for (Biquad& f : low_) f.clear();
    for (Biquad& f : high_) f.clear();
    memcpy(now_, target_, sizeof now_);
    if (style_) tune();
  }

  static double ratioOf(float semitones) { return pow(2.0, fminf(10.f, fmaxf(-12.f, semitones)) / 12.0); }

  void tune() {
    float pitch = now_[FX_PITCH] - 16, vibrato = now_[FX_VIBRATO];
    if (fabsf(pitch) > 0.05f || vibrato > 0.01f) pitched_ = true;
    float bend = vibrato > 0.01f ? vibrato * sinf(vibratoPhase_) : 0.f;
    ratio_ = ratioOf(pitch + bend);
    secondRatio_ = ratioOf(now_[FX_SECOND_PITCH] - 16 + bend);
    if (now_[FX_LOW_CUT] > 1)
      for (Biquad& f : low_) f.set(rate_, now_[FX_LOW_CUT], true);
    if (now_[FX_HIGH_CUT] > 1)
      for (Biquad& f : high_) f.set(rate_, now_[FX_HIGH_CUT], false);
    drive_ = 1 + now_[FX_DRIVE];
    makeup_ = 1.f / sqrtf(drive_);
    late_ = uint32_t(now_[FX_DELAY] * 0.001f * rate_);
    if (late_ > kEcho - 1) late_ = kEcho - 1;
    feedback_ = fminf(now_[FX_FEEDBACK], 0.8f);
  }

  void turn(float* phase, float hz) const {
    *phase += 6.28318531f * hz / rate_;
    if (*phase > 6.28318531f) *phase -= 6.28318531f;
  }

  float shape(float x) {
    turn(&vibratoPhase_, now_[FX_VIBRATO_HZ]);
    float y = pitched_ ? first_.run(x, ratio_) : x;
    if (now_[FX_SECOND] > 0) y += second_.run(x, secondRatio_) * now_[FX_SECOND];
    if (now_[FX_LOW_CUT] > 1)
      for (Biquad& f : low_) y = f.run(y);
    if (now_[FX_RING] > 0) {
      y += (y * sinf(ringPhase_) * 1.4f - y) * now_[FX_RING];
      turn(&ringPhase_, now_[FX_RING_HZ]);
    }
    if (now_[FX_CRUSH] > 0) {
      if (holdLeft_ <= 0) {
        held_ = roundf(y * 64.f) / 64.f;
        holdLeft_ += (1 + now_[FX_CRUSH]) * rate_ / 48000.f;
      }
      holdLeft_ -= 1;
      y = held_;
    }
    if (now_[FX_DRIVE] > 0) y = tanhf(y * drive_) * makeup_;
    if (now_[FX_HIGH_CUT] > 1)
      for (Biquad& f : high_) y = f.run(y);
    if (late_ > 0) {
      float late = echo_[(echoAt_ - late_) & (kEcho - 1)];
      echo_[echoAt_++ & (kEcho - 1)] = fxFlush(y + late * feedback_);
      y += late * now_[FX_DELAY_MIX];
    }
    return y * now_[FX_GAIN];
  }

  float rate_ = 48000.f;
  bool supported_ = false, pitched_ = false;
  uint32_t style_ = 0, wanted_ = 0;
  float target_[FX_PARAMS] = {0}, now_[FX_PARAMS] = {0};
  float gain_ = 1;
  double ratio_ = 1, secondRatio_ = 1;
  float drive_ = 1, makeup_ = 1, feedback_ = 0;
  float ringPhase_ = 0, vibratoPhase_ = 0, held_ = 0, holdLeft_ = 0;
  PitchShifter first_, second_;
  Biquad low_[2], high_[2];
  uint32_t late_ = 0, echoAt_ = 0;
  float echo_[kEcho];
};
