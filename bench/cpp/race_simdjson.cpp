// simdjson with C++26 reflection, the way its own chart uses it.
#include "common.h"
#include <simdjson.h>
#include "twitter_data.h"

#if !SIMDJSON_STATIC_REFLECTION
#error "this racer must be built with reflection, as in the chart"
#endif

// Borrowed strings are not supported by the reflection code, so this version is
// written by hand, asking for the fields in file order (simdjson's best case).
struct UserView {
  uint64_t id;
  std::string_view name, screen_name, location, description;
  bool verified;
  uint64_t followers_count, friends_count, statuses_count;
};
struct StatusView {
  std::string_view created_at;
  uint64_t id;
  std::string_view text;
  UserView user;
  uint64_t retweet_count, favorite_count;
};
struct TwitterView {
  std::vector<StatusView> statuses;
};

struct Shuffled {
  std::vector<std::shared_ptr<Status>> statuses;
};

template <class R> static inline auto must(R &&result) {
  auto copy = std::forward<R>(result);
  if (copy.error()) die("field");
  return copy.value_unsafe();
}

static void read_borrowed(simdjson::ondemand::document &doc, TwitterView &out) {
  auto statuses = must(must(doc.find_field("statuses")).get_array());
  for (auto item : statuses) {
    auto tweet = must(item.get_object());
    StatusView s;
    s.created_at = must(tweet.find_field("created_at").get_string());
    s.id = must(tweet.find_field("id").get_uint64());
    s.text = must(tweet.find_field("text").get_string());
    auto user = must(tweet.find_field("user").get_object());
    s.user.id = must(user.find_field("id").get_uint64());
    s.user.name = must(user.find_field("name").get_string());
    s.user.screen_name = must(user.find_field("screen_name").get_string());
    s.user.location = must(user.find_field("location").get_string());
    s.user.description = must(user.find_field("description").get_string());
    s.user.followers_count = must(user.find_field("followers_count").get_uint64());
    s.user.friends_count = must(user.find_field("friends_count").get_uint64());
    s.user.verified = must(user.find_field("verified").get_bool());
    s.user.statuses_count = must(user.find_field("statuses_count").get_uint64());
    s.retweet_count = must(tweet.find_field("retweet_count").get_uint64());
    s.favorite_count = must(tweet.find_field("favorite_count").get_uint64());
    out.statuses.push_back(s);
  }
}

int main(int argc, char **argv) {
  if (argc < 5) die("usage: job contender file ms");
  const char *job = argv[1], *who = argv[2];
  double ms = std::atof(argv[4]);
  std::string text = read_file(argv[3]);
  simdjson::padded_string padded(text);
  simdjson::ondemand::parser parser;

  if (is(job, "version")) {
    std::printf("simdjson %s, kernel %s\n", SIMDJSON_VERSION,
                std::string(simdjson::get_active_implementation()->name()).c_str());
    return 0;
  }

  if (is(job, "parse")) {
    race(job, who, text.size(), ms, [&] {
      simdjson::ondemand::document doc;
      if (parser.iterate(padded).get(doc)) die("iterate");
      TwitterData data;
      if (doc.get<TwitterData>().get(data)) die("get");
      keep(data);
    });
    return 0;
  }
  if (is(job, "parse_borrowed")) {
    race(job, who, text.size(), ms, [&] {
      simdjson::ondemand::document doc;
      if (parser.iterate(padded).get(doc)) die("iterate");
      TwitterView data;
      read_borrowed(doc, data);
      keep(data);
    });
    return 0;
  }

  simdjson::ondemand::document doc;
  if (parser.iterate(padded).get(doc)) die("iterate");
  TwitterData data;
  if (doc.get<TwitterData>().get(data)) die("get");
  std::string first;
  if (simdjson::builder::to_json(data, first)) die("to_json");
  if (is(job, "dump")) {
    std::fwrite(first.data(), 1, first.size(), stdout);
  } else if (is(job, "write")) {
    race(job, who, first.size(), ms, [&] {
      simdjson::builder::string_builder sb;
      simdjson::builder::append(sb, data);
      std::string_view out;
      if (sb.view().get(out)) die("view");
      if (out.size() != first.size()) die("size");
      keep(out);
    });
  } else if (is(job, "write_reuse")) {
    simdjson::builder::string_builder sb;
    race(job, who, first.size(), ms, [&] {
      sb.clear();
      simdjson::builder::append(sb, data);
      std::string_view out;
      if (sb.view().get(out)) die("view");
      if (out.size() != first.size()) die("size");
      keep(out);
    });
  } else if (is(job, "write_mixed")) {
    auto documents = shuffled<Shuffled>(data);
    simdjson::builder::string_builder sb;
    size_t next = 0, size = 0;
    auto write = [&] {
      sb.clear();
      simdjson::builder::append(sb, documents[next++ % documents.size()]);
      std::string_view out;
      if (sb.view().get(out)) die("view");
      keep(out);
      return out.size();
    };
    for (size_t i = 0; i < documents.size(); ++i) size += write();
    race(job, who, size / documents.size(), ms, write);
  }
}
