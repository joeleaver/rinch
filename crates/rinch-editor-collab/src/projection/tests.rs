//! The projection's unit tests, by area.

use std::rc::Rc;

use yrs::{Any, Array, Doc, Map, Out, ReadTxn, StateVector, Text, Transact};

use rinch_editor_core::{AttrValue, Attrs, Fragment, Mark, Node, Schema};

use crate::attr_value::{decode_mark_value, encode_mark_value};
use crate::error::CollabError;

use super::*;

mod atoms;
mod load;

fn schema() -> Rc<Schema> {
    Rc::new(Schema::starter_kit())
}
