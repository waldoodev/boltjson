"""The classes for bench/python/py_typed.py: what a program would write to work with these documents."""
import dataclasses
import typing


@dataclasses.dataclass
class User:
    id: int
    name: str
    screen_name: str
    location: str
    followers_count: int
    verified: bool


@dataclasses.dataclass
class Status:
    id: int
    created_at: str
    text: str
    user: User
    retweet_count: int
    favorite_count: int
    in_reply_to_status_id: int | None


@dataclasses.dataclass
class Tweets:
    """twitter.json, but only what is needed: 13 of about 90 members of each tweet."""
    statuses: list[Status]


@dataclasses.dataclass
class Event:
    description: str | None
    id: int
    logo: str | None
    name: str
    subTopicIds: list[int]
    subjectCode: str | None
    subtitle: str | None
    topicIds: list[int]


@dataclasses.dataclass
class Price:
    amount: int
    audienceSubCategoryId: int
    seatCategoryId: int


@dataclasses.dataclass
class Area:
    areaId: int
    blockIds: list[int]


@dataclasses.dataclass
class SeatCategory:
    areas: list[Area]
    seatCategoryId: int


@dataclasses.dataclass
class Performance:
    eventId: int
    id: int
    logo: str | None
    name: str | None
    prices: list[Price]
    seatCategories: list[SeatCategory]
    seatMapImage: str | None
    start: int
    venueCode: str


@dataclasses.dataclass
class Catalog:
    """citm_catalog.json with everything that is in it."""
    areaNames: dict[str, str]
    audienceSubCategoryNames: dict[str, str]
    blockNames: dict[str, str]
    events: dict[str, Event]
    performances: list[Performance]
    seatCategoryNames: dict[str, str]
    subTopicNames: dict[str, str]
    subjectNames: dict[str, str]
    topicNames: dict[str, str]
    topicSubTopics: dict[str, list[int]]
    venueNames: dict[str, str]


@dataclasses.dataclass
class Actor:
    id: int
    login: str
    url: str


@dataclasses.dataclass
class Repo:
    id: int
    name: str
    url: str


@dataclasses.dataclass
class GithubEvent:
    id: str
    type: str
    actor: Actor
    repo: Repo
    public: bool
    created_at: str


@dataclasses.dataclass
class Person:
    name: str
    age: int
    city: str
    id: int


@dataclasses.dataclass
class Embedding:
    object: str
    index: int
    embedding: list[float]


@dataclasses.dataclass
class Embeddings:
    data: list[Embedding]
    model: str


@dataclasses.dataclass
class Account:
    id: int
    name: str
    email: str
    active: bool


@dataclasses.dataclass
class Choice:
    index: int
    text: str


@dataclasses.dataclass
class Usage:
    total: int


@dataclasses.dataclass
class Answer:
    id: str
    created: int
    model: str
    choices: list[Choice]
    usage: Usage


# The document, and what it is read into.
CASES = {
    "tweets": ("twitter", Tweets),
    "catalog": ("citm_catalog", Catalog),
    "events": ("github_events", list[GithubEvent]),
    "people": ("people", list[Person]),
    "embeddings": ("vectors", Embeddings),
    "answer": ("small_answer", Answer),
    "account": ("small_user", Account),
}


def changed(kind, make, done):
    """The same type, but with other classes instead of the dataclasses in it."""
    if dataclasses.is_dataclass(kind):
        if kind not in done:
            hints = typing.get_type_hints(kind)
            done[kind] = make(kind, {name: changed(hint, make, done) for name, hint in hints.items()})
        return done[kind]
    args = typing.get_args(kind)
    if not args:
        return kind
    new = tuple(changed(arg, make, done) for arg in args)
    origin = typing.get_origin(kind)
    return typing.Union[new] if origin in (typing.Union, type(int | None)) else origin[new]


def with_slots(kind, hints):
    return dataclasses.make_dataclass(kind.__name__, list(hints.items()), slots=True)


def frozen(kind, hints):
    return dataclasses.make_dataclass(kind.__name__, list(hints.items()), frozen=True)


def typed_dict(kind, hints):
    return typing.TypedDict(kind.__name__, hints)


def struct(kind, hints):
    import msgspec
    return msgspec.defstruct(kind.__name__, list(hints.items()))


def pydantic_model(kind, hints):
    import pydantic
    return pydantic.create_model(kind.__name__, **{name: (hint, ...) for name, hint in hints.items()})


STYLES = {"plain": None, "slots": with_slots, "frozen": frozen, "dict": typed_dict, "struct": struct, "model": pydantic_model}


def model(case, style):
    file, kind = CASES[case]
    make = STYLES[style]
    return file, changed(kind, make, {}) if make else kind
