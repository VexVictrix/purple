//! The winit event loop handler: every window on the event loop's thread
//! (`inline`), or each on its own thread (`threaded`).

#[cfg(not(threaded))]
pub(crate) mod inline;
#[cfg(threaded)]
pub(crate) mod threaded;

#[cfg(not(threaded))]
pub(crate) use inline::Runner;
#[cfg(threaded)]
pub(crate) use threaded::Runner;
