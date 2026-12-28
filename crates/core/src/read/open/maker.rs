//! What another language has to know how to make.

use std::ops::Range;

use crate::error::Error;
use crate::read::arrays::{Numbers, Pack};
use crate::read::utf16::Wide;

/// Makes the values of another language.
pub trait Maker {
    type Value;
    /// An object that is not finished yet.
    type Object;
    /// The name of a member, ready to be used many times.
    type Name;
    /// An object to make others from.
    type Model;
    /// A string that is kept, in case that the same one comes again.
    type Kept;
    /// What a value has to become. If all of them are taken as they are, this is `()`, and then
    /// nothing of it is left in the program. The default is none that a value ever has.
    type Want: Copy + PartialEq + Default;
    type Error: From<Error>;

    /// Texts with other characters than ASCII come as wide ones if they are at least this
    /// long. This is only for speed, so they still can come as UTF-8.
    const WIDE: usize;

    fn null(&mut self, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn boolean(&mut self, value: bool, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn whole(&mut self, number: i64, want: Self::Want) -> Result<Self::Value, Self::Error>;
    /// For whole numbers of any length.
    fn large(&mut self, digits: &str, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn float(&mut self, number: f64, want: Self::Want) -> Result<Self::Value, Self::Error>;
    /// The text may be no UTF-8. This has to fail then.
    fn string(&mut self, text: &[u8]) -> Result<Self::Value, Self::Error>;
    fn wide(&mut self, text: Wide<'_>) -> Result<Self::Value, Self::Error>;
    fn keep(&mut self, string: &Self::Value) -> Self::Kept;
    fn again(&mut self, string: &Self::Kept) -> Self::Value;
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Self::Value>,
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;
    /// The same for a short list of numbers. This may fail although it is possible: then the list
    /// is read again, one number after the other.
    fn floats<const N: usize>(
        &mut self,
        numbers: [f64; N],
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;
    fn wholes<const N: usize>(
        &mut self,
        numbers: [i64; N],
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;

    /// Makes the name of a member. Some of them will be used very `often`. As above, this has
    /// to fail if the text is no UTF-8.
    fn name(
        &mut self,
        text: &[u8],
        often: bool,
        member: Self::Want,
    ) -> Result<Self::Name, Self::Error>;
    /// Makes an object without members.
    fn object(&mut self, want: Self::Want) -> Result<Self::Object, Self::Error>;
    /// Adds a member, or replaces the value if there is one with this name already.
    fn set(
        &mut self,
        object: &mut Self::Object,
        name: &Self::Name,
        value: Self::Value,
        member: Self::Want,
    ) -> Result<(), Self::Error>;
    /// The same for an object of a known shape. Each of its names is for another member, so the
    /// only value that can be there already is the one of the model.
    #[inline(always)]
    fn replace(
        &mut self,
        object: &mut Self::Object,
        name: &Self::Name,
        value: Self::Value,
        member: Self::Want,
    ) -> Result<(), Self::Error> {
        self.set(object, name, value, member)
    }
    /// The value of a member that is there.
    fn get(
        &mut self,
        object: &Self::Object,
        name: &Self::Name,
        member: Self::Want,
    ) -> Option<Self::Value>;
    /// How many members with different names there are.
    fn count(&mut self, object: &Self::Object) -> usize;
    fn finish(
        &mut self,
        object: Self::Object,
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;

    /// The same for an object without any members.
    #[inline(always)]
    fn empty(&mut self, want: Self::Want) -> Result<Self::Value, Self::Error> {
        let object = self.object(want)?;
        self.finish(object, want)
    }

    /// Keeps an object without lists and objects in it, to make copies later. These are the members
    /// that change, in the order in which they come.
    fn model(
        &mut self,
        object: Self::Object,
        change: &[(&Self::Name, Self::Want)],
        want: Self::Want,
    ) -> Self::Model;
    fn copy(&mut self, model: &Self::Model) -> Result<Self::Object, Self::Error>;
    /// The value of a member of a model.
    fn look_up(
        &mut self,
        model: &Self::Model,
        name: &Self::Name,
        member: Self::Want,
    ) -> Option<Self::Value>;
    /// Holds the place of a member that is not there yet.
    fn nothing(&mut self) -> Self::Value;

    /// Can it make the copy of a model at once, with everything that changes already in it?
    const AT_ONCE: bool = false;
    /// The values are those of all members that change and no others, in the order of `model`.
    #[inline(always)]
    fn at_once(
        &mut self,
        _: &Self::Model,
        _: &[(u32, Self::Value)],
        _: Self::Want,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }

    // All of the others are only for makers that want something.

    /// Is this value used at all? If not, it only has to be valid. No string is made for it, and
    /// it does not become a member.
    #[inline(always)]
    fn uses(&self, _: Self::Want) -> bool {
        true
    }
    /// Are the numbers of this list wanted in one piece? Then they come as an `array`, if there is
    /// nothing else in the list. Lists of such lists are fine, but only if all of a level have the
    /// same length. Otherwise it is read like any other list.
    #[inline(always)]
    fn packs(&self, _: Self::Want) -> Option<Pack> {
        None
    }
    fn array(
        &mut self,
        _: Numbers,
        _: &[usize],
        _: Self::Want,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// Is a number wanted with all of its digits? Then it comes as `digits`.
    #[inline(always)]
    fn is_exact(&self, _: Self::Want) -> bool {
        false
    }
    fn digits(&mut self, _: &str, _: Self::Want) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// What a string becomes in the end.
    #[inline(always)]
    fn text(&mut self, string: Self::Value, _: Self::Want) -> Result<Self::Value, Self::Error> {
        Ok(string)
    }
    /// A list or an object comes here. Returns what is wanted of it, now that this is known.
    #[inline(always)]
    fn opens(&mut self, want: Self::Want, _is_object: bool) -> Result<Self::Want, Self::Error> {
        Ok(want)
    }
    /// Are there objects that it has to look at before they are read, because they can be one of
    /// several kinds? Or lists and objects that somebody else makes?
    const CHOOSES: bool = false;
    /// Does it have to look at this object first?
    #[inline(always)]
    fn is_open(&self, _: Self::Want) -> bool {
        false
    }
    /// Is it clear already what is wanted of the object at this place of the document?
    #[inline(always)]
    fn known(&mut self, _start: usize, _: Self::Want) -> Option<Self::Want> {
        None
    }
    /// Finds out what is wanted of it. If it was read already as something that did not fit, it has
    /// to be something else now, and if nothing is left, this fails.
    fn choose(
        &mut self,
        _start: usize,
        want: Self::Want,
        _failed: Option<Self::Want>,
        _: &mut dyn Ahead,
    ) -> Result<Self::Want, Self::Error> {
        Ok(want)
    }
    /// Can it be that there is no such error if something else is wanted?
    fn is_unfit(&self, _: &Self::Error) -> bool {
        false
    }
    /// If nothing fits in the end, the first error counts, because what was tried first came
    /// closest. But does this one say so little that a later one is better, if that says more?
    fn is_vague(&self, _: &Self::Error) -> bool {
        false
    }
    /// Is it clear already that the object at this place can be something? Then the maker only
    /// wants to know if something else is better, and `choose` never fails.
    fn is_sure(&mut self, _start: usize, _want: Self::Want) -> bool {
        false
    }
    /// An object is not what it was read as. There could be something else that it fits, but trying
    /// that would take too long. Returns the error for it.
    #[cold]
    fn gives_up(&mut self, error: Self::Error) -> Self::Error {
        error
    }
    /// Can it be that `confirm` has something to say?
    #[inline(always)]
    fn has_news(&self) -> bool {
        false
    }
    /// The object at this place was read as what `choose` said. Is this still the best that it can
    /// be, now that everything in it is known? If not, this fails, and `choose` is asked again, as
    /// if the object did not fit. Then `is_sure` has to be true for it.
    fn confirm(
        &mut self,
        _start: usize,
        _want: Self::Want,
        _now: Self::Want,
        _: &mut dyn Ahead,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Does somebody else make this list or object of its text? Then it is read as if nobody uses
    /// it, and in the end, `of_text` gets its place in the document, and can look at everything in
    /// it.
    #[inline(always)]
    fn needs_text(&self, _: Self::Want, _is_object: bool) -> bool {
        false
    }
    fn of_text(
        &mut self,
        _: Range<usize>,
        _: Self::Want,
        _is_object: bool,
        _: &mut dyn Ahead,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// What is wanted of an item in a list, and if this is the same for all of them.
    #[inline(always)]
    fn item(&mut self, list: Self::Want, _index: usize) -> Result<Self::Want, Self::Error> {
        Ok(list)
    }
    #[inline(always)]
    fn are_alike(&self, _list: Self::Want) -> bool {
        true
    }
    /// What is wanted of the member with this name. If it is not used, the name may be no UTF-8,
    /// and this has to fail then.
    #[inline(always)]
    fn member(&mut self, object: Self::Want, _name: &[u8]) -> Result<Self::Want, Self::Error> {
        Ok(object)
    }
    /// Does it also depend on the other members of the object what is wanted of this one? Then
    /// nothing is learned about this object.
    #[inline(always)]
    fn depends(&self, _member: Self::Want) -> bool {
        false
    }
    /// Finds it out. The object starts at this place of the document.
    fn decide(
        &mut self,
        _start: usize,
        _object: Self::Want,
        member: Self::Want,
        _: &mut dyn Ahead,
    ) -> Result<Self::Want, Self::Error> {
        Ok(member)
    }
    /// Can several objects have the same value? If not, each of them gets one that was made for it.
    #[inline(always)]
    fn stays(&self, _: Self::Want) -> bool {
        true
    }
    /// A number for all documents that are read for the same purpose.
    #[inline(always)]
    fn purpose(&self) -> u64 {
        0
    }
    /// Reading ended with an error. It is about the list or object that starts at this place, or
    /// about the value that ends here.
    #[inline(always)]
    fn fails_at(&mut self, _position: usize) {}
}

/// The members of an object or the items of a list, before or after it is read.
pub trait Ahead {
    /// Goes to the next member. Returns its name and the text of its value. There is nothing at the
    /// end, or if the text is not JSON.
    fn member(&mut self) -> Option<(&[u8], &[u8])>;
    /// The same for a list. Returns the text of the next item.
    fn item(&mut self) -> Option<&[u8]>;
    /// The place in the document where the last one of them ends.
    fn place(&self) -> usize;
    /// Is there no other one after that?
    fn is_last(&self) -> bool;
    /// Looks at another list or object now, the one that starts at this place. With what this
    /// returns, `go_back` can go on where this was before.
    fn go_into(&mut self, start: usize) -> (usize, usize);
    fn go_back(&mut self, place: (usize, usize));
    /// How long the whole document is.
    fn size(&self) -> usize;
}
