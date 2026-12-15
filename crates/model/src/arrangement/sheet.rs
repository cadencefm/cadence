//! A sheet: the items written in one place. The song has one, every section has one that
//! all its instances play, and every instance has one of its own.

use super::item::Item;
use cadence_id::{InstanceId, ItemId, LaneId};
use std::collections::{HashMap, HashSet};

/// Why items do not make a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    /// Two items with one identity.
    Twice(ItemId),
    /// Two items over each other on a lane.
    Overlap { item: ItemId, with: ItemId },
}

/// Items of which no two lie over each other on a lane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    items: Vec<Item>,
}

impl Sheet {
    /// A sheet of these items, when no two share an identity and none lies over another
    /// on its lane: of two that do, the one that starts later is said to lie over the
    /// other.
    pub fn new(mut items: Vec<Item>) -> Result<Self, Clash> {
        let mut ids = HashSet::with_capacity(items.len());
        if let Some(twice) = items.iter().find(|item| !ids.insert(item.id())) {
            return Err(Clash::Twice(twice.id()));
        }
        items.sort_unstable_by_key(|item| (item.start(), item.id()));
        // In the order they start, an item that lies over any before it on its lane lies
        // over the one just before it there, which ends the latest.
        let mut last: HashMap<LaneId, &Item> = HashMap::new();
        for item in &items {
            match last.insert(item.lane(), item) {
                Some(before) if before.overlaps(item) => {
                    return Err(Clash::Overlap {
                        item: item.id(),
                        with: before.id(),
                    });
                }
                _ => {}
            }
        }
        Ok(Self { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The items, each lane's in the order they start.
    pub fn iter(&self) -> impl Iterator<Item = &Item> + '_ {
        self.items.iter()
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.items.iter().find(|item| item.id() == id)
    }

    /// An item to change where it lies. Nothing an item lets be changed this way moves
    /// it.
    pub(super) fn get_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.id() == id)
    }

    /// Every item, to change where it lies.
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Item> + '_ {
        self.items.iter_mut()
    }

    /// One lane's items, in the order they start.
    pub fn on(&self, lane: LaneId) -> impl Iterator<Item = &Item> + '_ {
        self.items.iter().filter(move |item| item.lane() == lane)
    }

    /// Writes a new item. One whose identity is already here, or that would lie over
    /// another on its lane, is refused.
    pub fn add(&mut self, item: Item) -> Result<(), Clash> {
        if self.get(item.id()).is_some() {
            return Err(Clash::Twice(item.id()));
        }
        self.replace(item)
    }

    /// Writes an item in place of the one with its identity: how an item that has been
    /// changed is put back. One that would now lie over another on its lane is refused,
    /// and the sheet is left as it was.
    pub(super) fn replace(&mut self, item: Item) -> Result<(), Clash> {
        let clash = self
            .items
            .iter()
            .find(|held| held.id() != item.id() && held.overlaps(&item));
        if let Some(held) = clash {
            return Err(Clash::Overlap {
                item: item.id(),
                with: held.id(),
            });
        }
        self.items.retain(|held| held.id() != item.id());
        let at = self
            .items
            .partition_point(|held| (held.start(), held.id()) < (item.start(), item.id()));
        self.items.insert(at, item);
        Ok(())
    }

    pub fn remove(&mut self, id: ItemId) -> Option<Item> {
        let at = self.items.iter().position(|item| item.id() == id)?;
        Some(self.items.remove(at))
    }

    /// Takes away everything written on a lane.
    pub(super) fn clear_lane(&mut self, lane: LaneId) {
        self.items.retain(|item| item.lane() != lane);
    }

    pub(super) fn forget_instance(&mut self, instance: InstanceId) {
        for item in &mut self.items {
            item.forget_instance(instance);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::item::What;
    use super::*;
    use cadence_id::id;

    const LANE: LaneId = id!(LaneId(1));
    const OTHER: LaneId = id!(LaneId(2));

    fn item(id: u64, lane: LaneId, start: i32, length: u32) -> Item {
        Item::new(ItemId::new(id).unwrap(), lane, start, length, What::Silence).unwrap()
    }

    fn ids(sheet: &Sheet) -> Vec<u64> {
        sheet.iter().map(|item| item.id().get()).collect()
    }

    #[test]
    fn a_sheet_keeps_each_lane_free_of_overlaps_and_in_order() {
        let mut sheet = Sheet::new(vec![item(1, LANE, 16, 16), item(2, LANE, 0, 16)]).unwrap();
        assert_eq!(ids(&sheet), [2, 1]);
        assert_eq!(sheet.add(item(3, OTHER, 8, 16)), Ok(()));
        let again = Clash::Twice(ItemId::new(3).unwrap());
        assert_eq!(sheet.add(item(3, OTHER, 32, 16)), Err(again));
        assert_eq!(
            sheet.add(item(4, LANE, 8, 16)),
            Err(Clash::Overlap {
                item: ItemId::new(4).unwrap(),
                with: ItemId::new(2).unwrap()
            })
        );
        assert_eq!(ids(&sheet), [2, 3, 1]);
        assert_eq!(sheet.on(LANE).count(), 2);
        assert_eq!(
            Sheet::new(vec![item(1, LANE, 0, 4), item(1, OTHER, 0, 4)]),
            Err(Clash::Twice(ItemId::new(1).unwrap()))
        );
    }

    #[test]
    fn a_sheet_made_at_once_holds_what_adding_each_in_turn_holds() {
        let given = [
            item(5, LANE, 32, 8),
            item(2, OTHER, 0, 64),
            item(3, LANE, 0, 16),
            item(4, LANE, 16, 16),
            item(1, LANE, -4, 4),
        ];
        let mut added = Sheet::default();
        for item in given.clone() {
            added.add(item).unwrap();
        }
        assert_eq!(Sheet::new(given.to_vec()), Ok(added));

        // Each item lies over one given long before it, and none over the next.
        let long = item(1, LANE, 0, 64);
        let mut over = vec![long, item(9, OTHER, 0, 4)];
        over.extend((2..8).map(|id| item(id, OTHER, 4 * id as i32, 4)));
        over.push(item(8, LANE, 60, 4));
        assert_eq!(
            Sheet::new(over),
            Err(Clash::Overlap {
                item: ItemId::new(8).unwrap(),
                with: ItemId::new(1).unwrap(),
            })
        );
    }

    #[test]
    fn an_item_put_back_moves_and_does_not_clash_with_itself() {
        let mut sheet = Sheet::new(vec![item(1, LANE, 0, 16), item(2, LANE, 16, 16)]).unwrap();
        assert_eq!(sheet.replace(item(1, LANE, 4, 12)), Ok(()));
        assert_eq!(sheet.replace(item(1, LANE, 32, 8)), Ok(()));
        assert_eq!(ids(&sheet), [2, 1]);
        assert_eq!(sheet.len(), 2);
        assert!(sheet.remove(ItemId::new(2).unwrap()).is_some());
        assert!(sheet.remove(ItemId::new(2).unwrap()).is_none());
        sheet.clear_lane(LANE);
        assert!(sheet.is_empty());
    }
}
