// Types with many numbers: the coordinates of canada.json, and vectors as AI
// services send them.
#pragma once
#include <array>
#include <cstdint>
#include <vector>

struct Geometry {
  std::vector<std::vector<std::array<double, 2>>> coordinates;
};
struct Feature {
  Geometry geometry;
};
struct Canada {
  std::vector<Feature> features;
};

struct Embedding {
  uint64_t index;
  std::vector<float> embedding;
};
struct Vectors {
  std::vector<Embedding> data;
};
