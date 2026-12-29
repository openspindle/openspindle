// The one OpenCASCADE call openspindle-cad makes: a STEP file read into its assembly tree, and
// each part's faces, edges, vertices and mesh (src/occt.cpp).
#pragma once

#include "rust/cxx.h"

namespace openspindle {

struct StepRead;

StepRead read_step(rust::Slice<const uint8_t> bytes, double deflection, double angle);

} // namespace openspindle
