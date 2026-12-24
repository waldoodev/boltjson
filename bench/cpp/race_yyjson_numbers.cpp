// yyjson with many numbers, read into the same types.
#include "common.h"
#include <yyjson.h>
#include "numbers.h"

static void read(yyjson_val *root, Canada &out) {
  size_t i, n, k, m, p, q;
  yyjson_val *item, *lines, *pair;
  yyjson_arr_foreach(yyjson_obj_get(root, "features"), i, n, item) {
    Feature feature;
    auto coordinates = yyjson_obj_get(yyjson_obj_get(item, "geometry"), "coordinates");
    yyjson_arr_foreach(coordinates, k, m, lines) {
      auto &line = feature.geometry.coordinates.emplace_back();
      line.reserve(yyjson_arr_size(lines));
      yyjson_arr_foreach(lines, p, q, pair) {
        if (yyjson_arr_size(pair) != 2) die("not a pair");
        line.push_back({yyjson_get_num(yyjson_arr_get(pair, 0)), yyjson_get_num(yyjson_arr_get(pair, 1))});
      }
    }
    out.features.push_back(std::move(feature));
  }
}

static void read(yyjson_val *root, Vectors &out) {
  size_t i, n, k, m;
  yyjson_val *item, *number;
  yyjson_arr_foreach(yyjson_obj_get(root, "data"), i, n, item) {
    Embedding e;
    e.index = yyjson_get_uint(yyjson_obj_get(item, "index"));
    auto numbers = yyjson_obj_get(item, "embedding");
    e.embedding.reserve(yyjson_arr_size(numbers));
    yyjson_arr_foreach(numbers, k, m, number) e.embedding.push_back(float(yyjson_get_num(number)));
    out.data.push_back(std::move(e));
  }
}

static void write(yyjson_mut_doc *doc, yyjson_mut_val *root, const Canada &data) {
  auto features = yyjson_mut_obj_add_arr(doc, root, "features");
  for (auto &feature : data.features) {
    auto geometry = yyjson_mut_obj_add_obj(doc, yyjson_mut_arr_add_obj(doc, features), "geometry");
    auto coordinates = yyjson_mut_obj_add_arr(doc, geometry, "coordinates");
    for (auto &lines : feature.geometry.coordinates) {
      auto line = yyjson_mut_arr_add_arr(doc, coordinates);
      for (auto &pair : lines) yyjson_mut_arr_append(line, yyjson_mut_arr_with_real(doc, pair.data(), 2));
    }
  }
}

static void write(yyjson_mut_doc *doc, yyjson_mut_val *root, const Vectors &data) {
  auto list = yyjson_mut_obj_add_arr(doc, root, "data");
  for (auto &e : data.data) {
    auto item = yyjson_mut_arr_add_obj(doc, list);
    yyjson_mut_obj_add_uint(doc, item, "index", e.index);
    yyjson_mut_obj_add_val(doc, item, "embedding",
                           yyjson_mut_arr_with_float(doc, e.embedding.data(), e.embedding.size()));
  }
}

template <class T> static int run(const char *job, bool parse, const char *who, const char *file, double ms) {
  std::string text = read_file(file);
  auto parse_it = [&] {
    yyjson_doc *doc = yyjson_read(text.data(), text.size(), 0);
    if (!doc) die("read");
    T data;
    read(yyjson_doc_get_root(doc), data);
    yyjson_doc_free(doc);
    keep(data);
    return data;
  };
  if (parse) {
    race(job, who, text.size(), ms, parse_it);
    return 0;
  }
  T data = parse_it();
  auto write_it = [&] {
    yyjson_mut_doc *doc = yyjson_mut_doc_new(nullptr);
    yyjson_mut_val *root = yyjson_mut_obj(doc);
    yyjson_mut_doc_set_root(doc, root);
    write(doc, root, data);
    size_t size = 0;
    char *out = yyjson_mut_write(doc, 0, &size);
    if (!out) die("write");
    keep(out);
    std::free(out);
    yyjson_mut_doc_free(doc);
    return size;
  };
  race(job, who, write_it(), ms, write_it);
  return 0;
}

int main(int argc, char **argv) {
  if (argc < 5) die("usage: job contender file ms");
  std::string job = argv[1];
  bool parse = job.starts_with("parse");
  if (job.ends_with("canada")) return run<Canada>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
  return run<Vectors>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
}
