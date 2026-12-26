use crate::*;

use flo_rope::*;

use futures::executor;
use futures::prelude::*;

use std::sync::*;

#[test]
fn mutable_rope_sends_changes_to_stream() {
    // Create a rope that copies changes from a mutable rope
    let mutable_rope        = RopeBindingMut::<usize, ()>::new();
    let mut rope_stream     = mutable_rope.follow_changes();

    // Write some data to the mutable rope
    mutable_rope.replace(0..0, vec![1, 2, 3, 4]);

    // Should get sent to the stream
    executor::block_on(async move {
        let next = rope_stream.next().await;

        assert!(next == Some(RopeAction::Replace(0..0, vec![1,2,3,4])));
    });
}

#[test]
fn mutable_rope_follow_changes_from_empty_reads_latest_content() {
    let rope = RopeBindingMut::<usize, u32>::new();
    rope.replace_attributes(0..0, vec![1, 2, 3], 1);

    // Pull the original content before creating the stream so the initial content cannot
    // simply be read from changes that are still waiting in the core's PullRope.
    assert!(rope.len() == 3);

    let mut rope_stream = rope.follow_changes_from_empty();

    // These edits happen after creating the stream but before its first read. Only the latest
    // state should be sent, rather than the original content followed by these edits.
    rope.replace(1..2, vec![8, 9]);
    rope.set_attributes(0..4, 7);

    let initial = executor::block_on(async { rope_stream.next().await });
    assert!(initial == Some(RopeAction::ReplaceAttributes(0..0, vec![1, 8, 9, 3], 7)));

    // Once the initial content has been read, the stream returns normal incremental edits.
    rope.replace(1..3, vec![10]);
    let change = executor::block_on(async { rope_stream.next().await });
    assert!(change == Some(RopeAction::Replace(1..3, vec![10])));
}

#[test]
fn follow_changes_from_empty_preserves_attribute_runs() {
    let rope = RopeBindingMut::<usize, u32>::new();
    rope.replace_attributes(0..0, vec![1, 2, 3, 4], 1);
    rope.set_attributes(2..4, 9);
    assert!(rope.len() == 4);

    let mut stream = rope.follow_changes_from_empty();
    let actions = executor::block_on(async {
        vec![stream.next().await, stream.next().await]
    });

    // Attribute runs are inserted in reverse order so that each insertion at position zero
    // reconstructs the original rope.
    assert!(actions == vec![
        Some(RopeAction::ReplaceAttributes(0..0, vec![3, 4], 9)),
        Some(RopeAction::ReplaceAttributes(0..0, vec![1, 2], 1)),
    ]);

    let mut mirror = AttributedRope::new();
    for action in actions.into_iter().flatten() {
        mirror.edit(action);
    }

    assert!(mirror.read_cells(0..4).cloned().collect::<Vec<_>>() == vec![1, 2, 3, 4]);
    assert!((0..4).map(|pos| mirror.read_attributes(pos).0).collect::<Vec<_>>() == vec![&1, &1, &9, &9]);
}

#[test]
fn rope_follow_changes_from_empty_reads_latest_content() {
    let cells       = bind(vec![1, 2, 3]);
    let cells_copy  = cells.clone();
    let rope        = RopeBinding::<usize, u32>::computed(move || cells_copy.get());
    let mut stream  = rope.follow_changes_from_empty();

    // The computed rope has not been read yet, so its first value should be the latest value.
    cells.set(vec![4, 5]);
    let initial = executor::block_on(async { stream.next().await });
    assert!(initial == Some(RopeAction::ReplaceAttributes(0..0, vec![4, 5], 0)));

    cells.set(vec![6, 7, 8]);
    let change = executor::block_on(async { stream.next().await });
    assert!(change == Some(RopeAction::Replace(0..2, vec![6, 7, 8])));
}

#[test]
fn watch_mutable_rope() {
    // Create a rope that copies changes from a mutable rope
    let mutable_rope        = RopeBindingMut::<usize, ()>::new();

    let change_count        = bind(0);
    let change_counter      = change_count.clone();
    let watcher             = mutable_rope.watch(notify(move || change_counter.set(change_counter.get() + 1)));
    let mut rope_stream     = mutable_rope.follow_changes();

    // Write some data to the mutable rope
    mutable_rope.replace(0..0, vec![1, 2, 3, 4]);

    // Watcher hasn't been read, so no changes
    executor::block_on(async { rope_stream.next().await });
    assert!(change_count.get() == 0);

    // Read from the watcher and replace again: should have some changes
    watcher.get();
    mutable_rope.replace(0..4, vec![1, 2, 3, 4, 5]);

    executor::block_on(async { rope_stream.next().await });
    assert!(change_count.get() == 1);

    // But we don't notify on another change until the watcher is read from again
    mutable_rope.replace(0..5, vec![1, 2, 3, 4]);

    executor::block_on(async { rope_stream.next().await });
    assert!(change_count.get() == 1);
}

#[test]
fn pull_from_mutable_binding() {
    // Create a rope that copies changes from a mutable rope
    let mutable_rope        = RopeBindingMut::<usize, ()>::new();
    let rope_copy           = RopeBinding::from_stream(mutable_rope.follow_changes());
    let mut rope_stream     = rope_copy.follow_changes();

    // Write some data to the mutable rope
    mutable_rope.replace(0..0, vec![1, 2, 3, 4]);

    // Wait for the change to arrive at the copy
    executor::block_on(async move {
        let next = rope_stream.next().await;
        assert!(next == Some(RopeAction::Replace(0..0, vec![1,2,3,4])))
    });

    // Read from the copy
    assert!(rope_copy.len() == 4);
    assert!(rope_copy.read_cells(0..4).collect::<Vec<_>>() == vec![1, 2, 3, 4]);
}

#[test]
fn concatenate_ropes() {
    // Create a LHS and RHS rope and a concatenation of both
    let lhs                 = RopeBindingMut::<usize, ()>::new();
    let rhs                 = RopeBindingMut::<usize, ()>::new();
    let chain               = lhs.chain(&rhs);

    // We need to wait for the changes to arrive on the concatenated rope to avoid racing when reading back
    let mut follow_chain    = chain.follow_changes();

    // Add to LHS
    lhs.replace(0..0, vec![1, 2, 3]);
    executor::block_on(async { follow_chain.next().await });
    println!("{:?}", chain.read_cells(0..3).collect::<Vec<_>>());
    assert!(chain.read_cells(0..3).collect::<Vec<_>>() == vec![1, 2, 3]);

    // Add to RHS
    rhs.replace(0..0, vec![10, 11, 12]);
    executor::block_on(async { follow_chain.next().await });
    println!("{:?}", chain.read_cells(0..6).collect::<Vec<_>>());
    assert!(chain.read_cells(0..6).collect::<Vec<_>>() == vec![1, 2, 3, 10, 11, 12]);

    // Edit LHS
    lhs.replace(1..2, vec![4, 5, 6]);
    executor::block_on(async { follow_chain.next().await });
    println!("{:?}", chain.read_cells(0..8).collect::<Vec<_>>());
    assert!(chain.read_cells(0..8).collect::<Vec<_>>() == vec![1, 4, 5, 6, 3, 10, 11, 12]);

    // Edit RHS
    rhs.replace(1..2, vec![20, 21, 22]);
    executor::block_on(async { follow_chain.next().await });
    println!("{:?}", chain.read_cells(0..10).collect::<Vec<_>>());
    assert!(chain.read_cells(0..10).collect::<Vec<_>>() == vec![1, 4, 5, 6, 3, 10, 20, 21, 22, 12]);
}

#[test]
fn map_ropes() {
    // Create a rope with some numbers in it
    let rope            = RopeBindingMut::<usize, ()>::new();
    rope.replace(0..0, vec![1, 2, 3]);

    // Create a mapped rope that adds one to the numbers
    let add_one         = rope.map(|val| val+1);

    // Check that it changes as the numbers change
    let mut follow_add  = add_one.follow_changes();

    executor::block_on(async { follow_add.next().await });
    assert!(add_one.read_cells(0..3).collect::<Vec<_>>() == vec![2, 3, 4]);

    rope.replace(1..1, vec![8, 9, 10]);
    executor::block_on(async { follow_add.next().await });
    assert!(add_one.read_cells(0..6).collect::<Vec<_>>() == vec![2, 9, 10, 11, 3, 4]);
}

#[test]
fn watch_computed_rope() {
    // Create a length binding and compute a rope from it
    let length          = bind(0);
    let length_copy     = length.clone();
    let rope            = RopeBinding::<_, ()>::computed(move || (0..length_copy.get()).into_iter().map(|idx| idx));

    // Follow a the rope changes so we can sync up with the changes
    let change_count    = bind(0);
    let change_counter  = change_count.clone();
    let watcher         = rope.watch(notify(move || change_counter.set(change_counter.get() + 1)));
    let mut follow_rope = rope.follow_changes();

    // Mess with the length
    length.set(1);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 1);
    assert!(change_count.get() == 0);

    watcher.get();
    length.set(3);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 3);
    assert!(change_count.get() == 1);

    length.set(2);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 2);
    assert!(change_count.get() == 1);

    watcher.get();
    length.set(10);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 10);
    assert!(change_count.get() == 2);
}

#[test]
fn computed_rope() {
    // Create a length binding and compute a rope from it
    let length          = bind(0);
    let length_copy     = length.clone();
    let rope            = RopeBinding::<_, ()>::computed(move || (0..length_copy.get()).into_iter().map(|idx| idx));

    // Follow a the rope changes so we can sync up with the changes
    let mut follow_rope = rope.follow_changes();

    // Mess with the length
    length.set(1);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 1);
    assert!(rope.read_cells(0..1).collect::<Vec<_>>() == vec![0]);

    length.set(3);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 3);
    assert!(rope.read_cells(0..3).collect::<Vec<_>>() == vec![0, 1, 2]);

    length.set(2);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 2);
    assert!(rope.read_cells(0..2).collect::<Vec<_>>() == vec![0, 1]);

    length.set(10);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 10);
    assert!(rope.read_cells(0..10).collect::<Vec<_>>() == vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

#[test]
fn computed_rope_using_diffs_1() {
    // Create a length binding and compute a rope from it
    let length          = bind(0);
    let length_copy     = length.clone();
    let rope            = RopeBinding::<_, ()>::computed_difference(move || (0..length_copy.get()).into_iter().map(|idx| idx));

    // Follow a the rope changes so we can sync up with the changes
    let mut follow_rope = rope.follow_changes();

    // Mess with the length
    length.set(1);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 1);
    assert!(rope.read_cells(0..1).collect::<Vec<_>>() == vec![0]);

    length.set(3);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 3);
    assert!(rope.read_cells(0..3).collect::<Vec<_>>() == vec![0, 1, 2]);

    length.set(2);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 2);
    assert!(rope.read_cells(0..2).collect::<Vec<_>>() == vec![0, 1]);

    length.set(10);
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == 10);
    assert!(rope.read_cells(0..10).collect::<Vec<_>>() == vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

#[test]
fn computed_rope_using_diffs_2() {
    // Create a length binding and compute a rope from it
    let length          = bind(0);
    let length_copy     = length.clone();
    let rope            = RopeBinding::<_, ()>::computed_difference(move || (0..length_copy.get()).into_iter().map(|idx| idx));

    // Follow a the rope changes so we can sync up with the changes
    let mut follow_rope = rope.follow_changes();

    // Mess with the length
    length.set(1);
    let diff = executor::block_on(async { follow_rope.next().await });
    assert!(diff == Some(RopeAction::Replace(0..0, vec![0])));

    length.set(3);
    let diff = executor::block_on(async { follow_rope.next().await });
    assert!(diff == Some(RopeAction::Replace(1..1, vec![1, 2])));

    length.set(2);
    let diff = executor::block_on(async { follow_rope.next().await });
    assert!(diff == Some(RopeAction::Replace(2..3, vec![])));

    length.set(10);
    let diff = executor::block_on(async { follow_rope.next().await });
    assert!(diff == Some(RopeAction::Replace(2..2, vec![2, 3, 4, 5, 6, 7, 8, 9])));
}

#[test]
fn computed_rope_using_diffs_3() {
    // Bind a list of items
    let items           = bind(vec![]);
    let items_copy      = items.clone();
    let rope            = RopeBinding::<_, ()>::computed_difference(move || items_copy.get());

    // Follow a the rope changes so we can sync up with the changes
    let mut follow_rope = rope.follow_changes();

    // Update the items (as we're using diffs these will test various ways of sending them across)
    let val = vec![1, 1, 1, 1];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == val.len());
    assert!(rope.read_cells(0..val.len()).collect::<Vec<_>>() == val);

    let val = vec![1, 1, 2, 2, 1, 1, 3, 3];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == val.len());
    assert!(rope.read_cells(0..val.len()).collect::<Vec<_>>() == val);

    let val = vec![1, 1, 1, 1];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == val.len());
    assert!(rope.read_cells(0..val.len()).collect::<Vec<_>>() == val);

    let val = vec![1, 2, 1, 3, 3, 1, 4, 4, 4, 1, 5, 5, 5, 5];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == val.len());
    assert!(rope.read_cells(0..val.len()).collect::<Vec<_>>() == val);

    let val = vec![1, 1, 1, 1];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });
    assert!(rope.len() == val.len());
    assert!(rope.read_cells(0..val.len()).collect::<Vec<_>>() == val);
}

#[test]
fn bind_rope_length_to_computed() {
    // Create a rope
    let items           = bind(vec![]);
    let items_copy      = items.clone();
    let rope            = RopeBinding::<_, ()>::computed_difference(move || items_copy.get());

    // Computed binding containing the rope length
    let rope_copy       = rope.clone();
    let rope_length     = computed(move || rope_copy.len());

    // Follow the rope so we know when it's updated
    let mut follow_rope = rope.follow_changes();

    // Initial length is 0
    assert!(rope_length.get() == 0);

    let is_changed      = Arc::new(Mutex::new(false));
    let is_changed_copy = is_changed.clone();
    rope_length.when_changed(notify(move || *is_changed_copy.lock().unwrap() = true)).keep_alive();

    // Rope length should update to 4
    let val = vec![1, 1, 1, 1];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });

    // Reading the rope length forces synchronisation with the binding (otherwise there's a race condition here)
    assert!(rope.len() == 4);

    assert!(rope_length.get() == 4);
    assert!(*is_changed.lock().unwrap() == true);
}

#[test]
fn bind_rope_mut_length_to_computed() {
    // Create a rope
    let rope            = RopeBindingMut::<_, ()>::new();

    // Computed binding containing the rope length
    let rope_copy       = rope.clone();
    let rope_length     = computed(move || rope_copy.len());

    // Follow the rope so we know when it's updated
    let mut follow_rope = rope.follow_changes();

    // Initial length is 0
    assert!(rope_length.get() == 0);

    let is_changed      = Arc::new(Mutex::new(false));
    let is_changed_copy = is_changed.clone();
    rope_length.when_changed(notify(move || *is_changed_copy.lock().unwrap() = true)).keep_alive();

    // Rope length should update to 4
    let val = vec![1, 1, 1, 1];
    rope.replace(0..0, val);
    executor::block_on(async { follow_rope.next().await });

    rope.len();

    assert!(rope_length.get() == 4);
    assert!(*is_changed.lock().unwrap() == true);
}

#[test]
fn bind_rope_read_cells_to_computed() {
    // Create a rope
    let items           = bind(vec![]);
    let items_copy      = items.clone();
    let rope            = RopeBinding::<_, ()>::computed_difference(move || items_copy.get());

    // Computed binding containing the rope length
    let rope_copy       = rope.clone();
    let rope_cells      = computed(move || rope_copy.read_cells(0..2).collect::<Vec<_>>());

    // Follow the rope so we know when it's updated
    let mut follow_rope = rope.follow_changes();

    // Initial length is 0
    assert!(rope_cells.get() == vec![]);

    let is_changed      = Arc::new(Mutex::new(false));
    let is_changed_copy = is_changed.clone();
    rope_cells.when_changed(notify(move || *is_changed_copy.lock().unwrap() = true)).keep_alive();

    // Update the cells
    let val = vec![1, 1, 1, 1];
    items.set(val.clone());
    executor::block_on(async { follow_rope.next().await });

    rope.len();

    assert!(rope_cells.get() == vec![1,1]);
    assert!(*is_changed.lock().unwrap() == true);
}

#[test]
fn bind_rope_mut_read_cells_to_computed() {
    // Create a rope
    let rope            = RopeBindingMut::<_, ()>::new();

    // Computed binding containing the rope length
    let rope_copy       = rope.clone();
    let rope_cells      = computed(move || rope_copy.read_cells(0..2).collect::<Vec<_>>());

    // Follow the rope so we know when it's updated
    let mut follow_rope = rope.follow_changes();

    // Initial length is 0
    assert!(rope_cells.get() == vec![]);

    let is_changed      = Arc::new(Mutex::new(false));
    let is_changed_copy = is_changed.clone();
    rope_cells.when_changed(notify(move || *is_changed_copy.lock().unwrap() = true)).keep_alive();

    // Update the cells
    let val = vec![1, 1, 1, 1];
    rope.replace(0..0, val);
    executor::block_on(async { follow_rope.next().await });

    rope.len();

    assert!(rope_cells.get() == vec![1,1]);
    assert!(*is_changed.lock().unwrap() == true);
}

#[test]
fn following_rope_generates_when_changed() {
    // Create a rope
    let rope            = RopeBindingMut::<_, ()>::new();
    let following_rope  = RopeBinding::from_stream(rope.follow_changes());

    // Computed binding containing the rope length
    let rope_copy       = following_rope.clone();
    let rope_cells      = computed(move || rope_copy.read_cells(0..2).collect::<Vec<_>>());

    // Follow the rope so we know when it's updated
    let mut follow_rope = following_rope.follow_changes();

    // Initial length is 0
    assert!(rope_cells.get() == vec![]);

    let is_changed      = Arc::new(Mutex::new(false));
    let is_changed_copy = is_changed.clone();
    rope_cells.when_changed(notify(move || *is_changed_copy.lock().unwrap() = true)).keep_alive();

    // Update the cells
    let val = vec![1, 1, 1, 1];
    rope.replace(0..0, val);
    executor::block_on(async { follow_rope.next().await });

    rope.len();
    following_rope.len();

    assert!(*is_changed.lock().unwrap() == true);
    assert!(rope_cells.get() == vec![1,1]);
}

#[test]
fn retain_cells_1() {
    // Create a rope
    let rope = RopeBindingMut::<_, ()>::new();

    // Load with numbers from 0 to 10
    rope.replace(0..0, 0..10);

    // Retain the even numbers
    rope.retain_cells(|x| (x%2) == 0);

    // Rope should contain 5 even numbers
    assert!(rope.len() == 5);
    assert!(rope.read_cells(0..5).collect::<Vec<_>>() == vec![0, 2, 4, 6, 8]);
}

#[test]
fn retain_cells_2() {
    // Create a rope
    let rope = RopeBindingMut::<_, ()>::new();

    // Load with numbers from 0 to 10
    rope.replace(0..0, 0..10);

    // Retain the odd numbers
    rope.retain_cells(|x| (x%2) == 1);

    // Rope should contain 5 odd numbers
    assert!(rope.len() == 5);
    assert!(rope.read_cells(0..5).collect::<Vec<_>>() == vec![1, 3, 5, 7, 9]);
}

#[test]
fn retain_cells_3() {
    // Create a rope
    let rope = RopeBindingMut::<_, ()>::new();

    // Load with numbers from 0 to 10
    rope.replace(0..0, 0..10);

    // Retain the first and last numbers
    rope.retain_cells(|x| *x < 1 || *x > 8);

    // Rope should contain the first and the last numbers
    assert!(rope.len() == 2);
    assert!(rope.read_cells(0..5).collect::<Vec<_>>() == vec![0, 9]);
}

#[test]
fn retain_cells_4() {
    // Create a rope
    let rope = RopeBindingMut::<_, ()>::new();

    // Load with numbers from 0 to 10
    rope.replace(0..0, 0..10);

    // Retain the first numbers
    rope.retain_cells(|x| *x < 5);

    // Rope should contain the first 5 numbers
    assert!(rope.len() == 5);
    assert!(rope.read_cells(0..5).collect::<Vec<_>>() == vec![0, 1, 2, 3, 4]);
}

#[test]
fn retain_cells_5() {
    // Create a rope
    let rope = RopeBindingMut::<_, ()>::new();

    // Load with numbers from 0 to 10
    rope.replace(0..0, 0..10);

    // Retain the last numbers
    rope.retain_cells(|x| *x >= 5);

    // Rope should contain the last 5 numbers
    assert!(rope.len() == 5);
    assert!(rope.read_cells(0..5).collect::<Vec<_>>() == vec![5, 6, 7, 8, 9]);
}

#[test]
fn rope_stream_returns_multiple_edits_in_order() {
    // Create a rope and a stream following its changes
    let rope            = RopeBindingMut::<usize, ()>::new();
    let mut rope_stream = rope.follow_changes();

    // Set up some initial content and drain the initial action from the stream
    rope.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    executor::block_on(async { rope_stream.next().await });

    // Perform two edits without reading from the stream in between so that the PullRope batches
    // them into a single pull. The first edit inserts extra cells, which shifts the position of
    // the second edit.
    rope.replace(1..3, vec![20, 21, 22, 23]);       // -> [1, 20, 21, 22, 23, 4, 5, 6, 7, 8, 9, 10]
    rope.replace(8..10, vec![80]);                  // -> [1, 20, 21, 22, 23, 4, 5, 6, 80, 9, 10]

    // Read the two batched actions from the stream
    let first_action    = executor::block_on(async { rope_stream.next().await });
    let second_action   = executor::block_on(async { rope_stream.next().await });

    // Apply the actions in the order they were received to a rope mirroring the original state
    let mut mirror = AttributedRope::<usize, ()>::new();
    mirror.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

    for action in vec![first_action, second_action].into_iter().flatten() {
        mirror.edit(action);
    }

    // The edits should mirror the changes to the source rope exactly when applied in stream order
    let expected = rope.read_cells(0..rope.len()).collect::<Vec<_>>();
    let actual   = mirror.read_cells(0..mirror.len()).cloned().collect::<Vec<_>>();

    assert!(actual == expected, "Edits received from the stream did not mirror the source rope when applied in order (mirror: {:?}, expected: {:?})", actual, expected);
}

// Extracts the starting position of the range an action edits
fn action_range_start<Cell, Attribute>(action: &RopeAction<Cell, Attribute>) -> usize {
    match action {
        RopeAction::Replace(range, _)              => range.start,
        RopeAction::SetAttributes(range, _)        => range.start,
        RopeAction::ReplaceAttributes(range, _, _) => range.start,
    }
}

#[test]
fn rope_stream_batched_edits_return_in_descending_order() {
    // Three batched edits at spread-out positions
    let rope            = RopeBindingMut::<usize, ()>::new();
    let mut rope_stream = rope.follow_changes();

    rope.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    executor::block_on(async { rope_stream.next().await });   // drain initial

    // Batched so the PullRope collects them into a single pull
    rope.replace(1..2, vec![20, 21]);        // grow at a low position
    rope.replace(5..6, vec![50]);            // replace at a mid position
    rope.replace(9..11, vec![90, 91, 92]);   // grow at a high position

    // Collect the three batched actions
    let actions = executor::block_on(async {
        let mut actions = vec![];
        for _ in 0..3 {
            actions.push(rope_stream.next().await);
        }
        actions
    });

    // PullRope returns batched edits highest-position first so they can be applied directly to a
    // rope in the original state; the stream should preserve that order (not reverse it)
    let starts = actions.iter().map(|action| match action {
        Some(action) => action_range_start(action),
        None         => panic!("stream ended before all three actions were read"),
    }).collect::<Vec<_>>();

    assert!(starts[0] > starts[1] && starts[1] > starts[2],
        "batched actions were not returned in descending position order: {:?}", starts);

    // Applying them in the received order should mirror the source rope
    let mut mirror = AttributedRope::<usize, ()>::new();
    mirror.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);

    for action in actions.into_iter().flatten() {
        mirror.edit(action);
    }

    let expected = rope.read_cells(0..rope.len()).collect::<Vec<_>>();
    let actual   = mirror.read_cells(0..mirror.len()).cloned().collect::<Vec<_>>();
    assert!(actual == expected, "mirror {:?} != source {:?}", actual, expected);
}

#[test]
fn rope_stream_batched_edits_across_multiple_pulls() {
    // Checks that a batch that is still draining keeps its order when a new batch arrives:
    // the remainder of the first batch must be returned before the second batch's actions
    let rope            = RopeBindingMut::<usize, ()>::new();
    let mut rope_stream = rope.follow_changes();

    rope.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    executor::block_on(async { rope_stream.next().await });   // drain initial

    // First batch: two edits (pulled together)
    rope.replace(1..3, vec![20, 21, 22, 23]);
    rope.replace(8..10, vec![80]);

    // Read only the first action of the first batch, leaving the rest draining
    let a1 = executor::block_on(async { rope_stream.next().await });

    // Second batch: two more edits while the first batch is still draining
    rope.replace(0..1, vec![100]);
    rope.replace(9..11, vec![200, 201]);

    // Read the remaining three actions (one left from batch one, then two from batch two)
    let a2 = executor::block_on(async { rope_stream.next().await });
    let a3 = executor::block_on(async { rope_stream.next().await });
    let a4 = executor::block_on(async { rope_stream.next().await });

    // Apply all four in received order to a mirror of the initial state
    let mut mirror = AttributedRope::<usize, ()>::new();
    mirror.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

    for action in vec![a1, a2, a3, a4].into_iter().flatten() {
        mirror.edit(action);
    }

    let expected = rope.read_cells(0..rope.len()).collect::<Vec<_>>();
    let actual   = mirror.read_cells(0..mirror.len()).cloned().collect::<Vec<_>>();
    assert!(actual == expected, "mirror {:?} != source {:?}", actual, expected);
}

#[test]
fn rope_stream_multiple_streams_receive_same_order() {
    // Two independent streams on the same rope should both receive the batched edits in the same order
    let rope         = RopeBindingMut::<usize, ()>::new();
    let mut stream_a = rope.follow_changes();
    let mut stream_b = rope.follow_changes();

    rope.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    executor::block_on(async { stream_a.next().await });   // drain initial on both streams
    executor::block_on(async { stream_b.next().await });

    // Batched edits
    rope.replace(1..3, vec![20, 21, 22, 23]);
    rope.replace(8..10, vec![80]);

    let a1 = executor::block_on(async { stream_a.next().await });
    let a2 = executor::block_on(async { stream_a.next().await });
    let b1 = executor::block_on(async { stream_b.next().await });
    let b2 = executor::block_on(async { stream_b.next().await });

    assert!(a1 == b1 && a2 == b2, "streams received different actions/order: a=({:?}, {:?}), b=({:?}, {:?})", a1, a2, b1, b2);

    // The received order should mirror the source rope
    let mut mirror = AttributedRope::<usize, ()>::new();
    mirror.replace(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

    for action in vec![a1, a2].into_iter().flatten() {
        mirror.edit(action);
    }

    let expected = rope.read_cells(0..rope.len()).collect::<Vec<_>>();
    let actual   = mirror.read_cells(0..mirror.len()).cloned().collect::<Vec<_>>();
    assert!(actual == expected, "mirror {:?} != source {:?}", actual, expected);
}

#[test]
fn rope_stream_many_batched_edits_in_order() {
    // Five length-changing edits, made high-to-low so each edit's position is stable.
    // Both the descending-order assertion and the mirror check are sensitive to reversal here.
    let rope            = RopeBindingMut::<usize, ()>::new();
    let mut rope_stream = rope.follow_changes();

    rope.replace(0..0, (0..20).collect::<Vec<_>>());
    executor::block_on(async { rope_stream.next().await });   // drain initial

    rope.replace(16..18, vec![100, 101, 102]);
    rope.replace(12..14, vec![120]);
    rope.replace(8..10, vec![80, 81, 82, 83]);
    rope.replace(4..6, vec![40]);
    rope.replace(0..1, vec![0, 1, 2]);

    // Collect the five batched actions
    let actions = executor::block_on(async {
        let mut actions = vec![];
        for _ in 0..5 {
            actions.push(rope_stream.next().await);
        }
        actions
    });

    // Should be returned highest-position first
    let starts = actions.iter().map(|action| match action {
        Some(action) => action_range_start(action),
        None         => panic!("stream ended before all five actions were read"),
    }).collect::<Vec<_>>();

    assert!(starts.windows(2).all(|w| w[0] > w[1]),
        "batched actions were not returned in descending position order: {:?}", starts);

    // Applying them in received order should mirror the source rope
    let mut mirror = AttributedRope::<usize, ()>::new();
    mirror.replace(0..0, (0..20).collect::<Vec<_>>());

    for action in actions.into_iter().flatten() {
        mirror.edit(action);
    }

    let expected = rope.read_cells(0..rope.len()).collect::<Vec<_>>();
    let actual   = mirror.read_cells(0..mirror.len()).cloned().collect::<Vec<_>>();
    assert!(actual == expected, "mirror {:?} != source {:?}", actual, expected);
}

// Reads the cells and the attribute at each position from a rope binding snapshot
fn snapshot_cells_and_attributes<R>(rope: &R) -> (Vec<usize>, Vec<u32>)
where
    R: Bound<Value = AttributedRope<usize, u32>>,
{
    let snapshot = rope.get();
    let len      = snapshot.len();
    let cells    = snapshot.read_cells(0..len).cloned().collect::<Vec<_>>();
    let attrs    = (0..len).map(|pos| snapshot.read_attributes(pos).0.clone()).collect::<Vec<_>>();
    (cells, attrs)
}

#[test]
fn rope_stream_batched_attribute_edits_in_order() {
    // Batched edits that change attributes as well as cells; pull_changes splits attribute
    // changes into ReplaceAttributes actions, which must also arrive in the correct order
    let rope            = RopeBindingMut::<usize, u32>::new();
    let mut rope_stream = rope.follow_changes();

    rope.replace_attributes(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 1);
    executor::block_on(async { rope_stream.next().await });   // drain initial

    // Batched: attribute change at a low range, cell replacement at a high range
    rope.set_attributes(1..3, 9);
    rope.replace(6..8, vec![60, 61, 62]);

    let a1 = executor::block_on(async { rope_stream.next().await });
    let a2 = executor::block_on(async { rope_stream.next().await });

    // Highest-position action first
    let s1 = a1.as_ref().map(action_range_start);
    let s2 = a2.as_ref().map(action_range_start);
    assert!(matches!((s1, s2), (Some(x), Some(y)) if x > y),
        "attribute actions not in descending order: {:?}, {:?}", a1, a2);

    // Apply in received order to a mirror and compare cells + attributes
    let mut mirror = AttributedRope::<usize, u32>::new();
    mirror.replace_attributes(0..0, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 1);

    for action in vec![a1, a2].into_iter().flatten() {
        mirror.edit(action);
    }

    let expected = snapshot_cells_and_attributes(&rope);
    let len      = mirror.len();
    let actual   = (
        mirror.read_cells(0..len).cloned().collect::<Vec<_>>(),
        (0..len).map(|pos| mirror.read_attributes(pos).0.clone()).collect::<Vec<_>>(),
    );

    assert!(actual == expected, "attribute mirror {:?} != source {:?}", actual, expected);
}
