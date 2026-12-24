// yyjson, RapidJSON and nlohmann, using the chart's own conversion code.
#include "common.h"
#include <stdexcept>
#include "yyjson_twitter_data.h"
#include "rapidjson_twitter_data.h"
#include "nlohmann_twitter_data.h"

int main(int argc, char **argv) {
  if (argc < 5) die("usage: job contender file ms");
  const char *job = argv[1], *who = argv[2];
  double ms = std::atof(argv[4]);
  std::string text = read_file(argv[3]);

  if (is(job, "parse")) {
    if (is(who, "yyjson"))
      race(job, who, text.size(), ms, [&] { auto d = yyjson_deserialize(text); keep(d); });
    else if (is(who, "RapidJSON"))
      race(job, who, text.size(), ms, [&] { auto d = rapidjson_deserialize(text); keep(d); });
    else
      race(job, who, text.size(), ms, [&] { auto d = nlohmann_deserialize(text); keep(d); });
    return 0;
  }

  TwitterData data = yyjson_deserialize(text);
  if (is(who, "yyjson")) {
    size_t n = yyjson_serialize(data).size();
    race(job, who, n, ms, [&] { auto s = yyjson_serialize(data); keep(s); });
  } else if (is(who, "RapidJSON")) {
    size_t n = rapidjson_serialize(data).size();
    race(job, who, n, ms, [&] { auto s = rapidjson_serialize(data); keep(s); });
  } else {
    size_t n = nlohmann_serialize(data).size();
    race(job, who, n, ms, [&] { auto s = nlohmann_serialize(data); keep(s); });
  }
}
