#pragma once
#include <math.h>
#include <stdint.h>
#include <string.h>

enum VoiceEffect : uint32_t {
  FX_NONE = 0,
  FX_DEEP = 1,
  FX_HIGH = 2,
  FX_ROBOT = 3,
  FX_RADIO = 4,
  FX_ECHO = 5,
  FX_MONSTER = 6,
  FX_COUNT = 7,
};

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
    pitch_.prepare(rate);
    for (Biquad& f : low_) f.set(rate, 3000.f, false);
    for (Biquad& f : high_) f.set(rate, 400.f, true);
    effect_ = wanted_ = FX_NONE;
    gain_ = 1;
    clear();
  }

  bool begin(uint32_t effect, uint32_t percent) {
    if (!supported_) return false;
    wanted_ = effect < FX_COUNT ? effect : uint32_t(FX_NONE);
    float target = float(percent < 100 ? percent : 100) / 100.f;
    amount_ = effect_ == FX_NONE ? target : amount_ + (target - amount_) * 0.3f;
    tune();
    return wanted_ != FX_NONE || effect_ != FX_NONE || gain_ < 1;
  }

  float run(float x) {
    float step = 1.f / (0.005f * rate_);
    if (wanted_ != effect_) {
      gain_ -= step;
      if (gain_ <= 0) {
        gain_ = 0;
        effect_ = wanted_;
        clear();
        tune();
      }
    } else if (gain_ < 1) {
      gain_ = fminf(1.f, gain_ + step);
    }
    return shape(x) * gain_;
  }

 private:
  static const uint32_t kEcho = 65536;

  void clear() {
    pitch_.clear();
    memset(echo_, 0, sizeof echo_);
    echoAt_ = 0;
    phase_ = 0;
    for (Biquad& f : low_) f.clear();
    for (Biquad& f : high_) f.clear();
  }

  void tune() {
    float semitones = 0;
    if (effect_ == FX_DEEP) semitones = -(2 + 6 * amount_);
    if (effect_ == FX_HIGH) semitones = 2 + 8 * amount_;
    if (effect_ == FX_MONSTER) semitones = -(5 + 7 * amount_);
    ratio_ = pow(2.0, semitones / 12.0);
    drive_ = effect_ == FX_RADIO ? 2 + 10 * amount_ : 2 + 4 * amount_;
    makeup_ = 1.f / sqrtf(drive_);
  }

  float delayed(float seconds) const { return echo_[(echoAt_ - uint32_t(seconds * rate_)) & (kEcho - 1)]; }
  void remember(float x) { echo_[echoAt_++ & (kEcho - 1)] = fxFlush(x); }

  float shape(float x) {
    switch (effect_) {
      case FX_DEEP:
      case FX_HIGH:
        return pitch_.run(x, ratio_);
      case FX_MONSTER:
        return tanhf(pitch_.run(x, ratio_) * drive_) * makeup_ * 1.4f;
      case FX_ROBOT: {
        float ring = x * sinf(phase_) * 1.4f;
        phase_ += 6.28318531f * 60.f / rate_;
        if (phase_ > 6.28318531f) phase_ -= 6.28318531f;
        float wet = 0.3f + 0.7f * amount_;
        float y = x + (ring - x) * wet + delayed(0.008f) * 0.6f * wet;
        remember(y);
        return y * 0.8f;
      }
      case FX_RADIO: {
        float y = x;
        for (Biquad& f : high_) y = f.run(y);
        y = tanhf(y * drive_) * makeup_ * 1.4f;
        for (Biquad& f : low_) y = f.run(y);
        return y;
      }
      case FX_ECHO: {
        float late = delayed(0.25f);
        remember(x + late * (0.2f + 0.4f * amount_));
        return x + late * (0.3f + 0.4f * amount_);
      }
      default:
        return x;
    }
  }

  float rate_ = 48000.f;
  bool supported_ = false;
  uint32_t effect_ = FX_NONE, wanted_ = FX_NONE;
  float amount_ = 0.5f, gain_ = 1;
  double ratio_ = 1;
  float drive_ = 1, makeup_ = 1, phase_ = 0;
  PitchShifter pitch_;
  Biquad low_[2], high_[2];
  float echo_[kEcho];
  uint32_t echoAt_ = 0;
};
