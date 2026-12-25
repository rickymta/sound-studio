// A small C interface over Signalsmith Stretch, stereo only.
//
// Every function is `noexcept` and catches everything: an exception must never
// reach Rust. Failures come back as a null pointer or `false`.

#include "signalsmith-stretch/signalsmith-stretch.h"

#include <new>

#if defined(_M_X64) || defined(__x86_64__)
#include <xmmintrin.h>
// Treats numbers too small to hear as zero. They can slow a fade-out down a lot.
class FlushDenormals {
	unsigned int saved;
public:
	FlushDenormals() : saved(_mm_getcsr()) {
		_mm_setcsr(saved | 0x8040);
	}
	~FlushDenormals() {
		_mm_setcsr(saved);
	}
};
#else
struct FlushDenormals {
	FlushDenormals() {}
};
#endif

using Stretch = signalsmith::stretch::SignalsmithStretch<float>;

struct PitchShim {
	// A fixed seed: the default constructor asks the system for one, which can throw.
	Stretch stretch{1L};
};

extern "C" {

// Null when it could not be created.
PitchShim *pitch_shim_new(int block, int interval) noexcept {
	PitchShim *shim = nullptr;
	try {
		shim = new PitchShim();
		// Without `splitComputation`, which would even out the load for one more interval of latency.
		shim->stretch.configure(2, block, interval, false);
		return shim;
	} catch (...) {
		delete shim;
		return nullptr;
	}
}

void pitch_shim_free(PitchShim *shim) noexcept {
	delete shim;
}

int pitch_shim_latency(const PitchShim *shim) noexcept {
	return shim->stretch.inputLatency() + shim->stretch.outputLatency();
}

// Forgets all sound heard so far.
bool pitch_shim_reset(PitchShim *shim) noexcept {
	try {
		shim->stretch.reset();
		return true;
	} catch (...) {
		return false;
	}
}

bool pitch_shim_set_semitones(PitchShim *shim, float semitones) noexcept {
	try {
		// Above 8 kHz the spectrum is moved rather than scaled, which keeps cymbals natural.
		shim->stretch.setTransposeSemitones(semitones, 8000.0f/48000.0f);
		return true;
	} catch (...) {
		return false;
	}
}

// Reads and writes `frames` samples through each of the four pointers.
bool pitch_shim_process(PitchShim *shim, const float *left_in, const float *right_in,
		float *left_out, float *right_out, int frames) noexcept {
	try {
		FlushDenormals flush;
		const float *inputs[2] = {left_in, right_in};
		float *outputs[2] = {left_out, right_out};
		shim->stretch.process(inputs, frames, outputs, frames);
		return true;
	} catch (...) {
		return false;
	}
}

}
