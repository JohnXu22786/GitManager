//! Fallible, insertion-only ordered arena. Physical indexes are internal;
//! the root remains index zero after rotations. Traversal is canonical key order.
use super::{try_reserve, AllocationContext, AllocationFailure, AllocationFailureKind, AllocationSite};
use std::{cmp::Ordering, mem, num::NonZeroUsize};

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArenaGrowthForTest {
    pub stage:&'static str, pub ordinal:usize,
    pub site:AllocationSite, pub bytes:usize, pub succeeded:bool,
}
#[cfg(test)]
thread_local! {
    static ARENA_FIELD_RANGES: std::cell::RefCell<Option<Vec<ArenaFieldRangeForTest>>> = const {std::cell::RefCell::new(None)};
    static ARENA_GROWTHS: std::cell::RefCell<Option<Vec<ArenaGrowthForTest>>> = const {std::cell::RefCell::new(None)};
    static ARENA_SELECTED_EXTERNAL: std::cell::Cell<Option<*const AllocationContext>> = const {std::cell::Cell::new(None)};
    static ARENA_FOREIGN_BINDS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
    static ARENA_CURSOR: std::cell::Cell<Option<*const AllocationContext>> = const {std::cell::Cell::new(None)};
    static ARENA_RESTORED_MOVES: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
    static ARENA_MOVED_GROWTHS: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
    static ENTRY_EDGES: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
    static LOOKUP_VISITS: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
    static ROTATIONS: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
}
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArenaFieldRangeForTest {
    pub field:&'static str, pub first:usize, pub last:usize, pub succeeded:bool,
}
#[cfg(test)]
pub(crate) fn with_arena_field_ranges_for_test<T>(run:impl FnOnce()->T)->(T,Vec<ArenaFieldRangeForTest>){
    struct Reset;
    impl Drop for Reset{fn drop(&mut self){ARENA_FIELD_RANGES.with(|v|{v.borrow_mut().take();});}}
    ARENA_FIELD_RANGES.with(|v|{assert!(v.borrow().is_none());v.replace(Some(Vec::new()));});
    let _reset=Reset;
    let result=run();
    (result,ARENA_FIELD_RANGES.with(|v|v.borrow_mut().take().unwrap()))
}
#[cfg(test)]
pub(crate) fn observe_arena_field_for_test<T,E>(
    cx:&mut AllocationContext,field:&'static str,run:impl FnOnce(&mut AllocationContext)->Result<T,E>,
)->Result<T,E>{
    let enabled=ARENA_FIELD_RANGES.with(|v|v.borrow().is_some())
        && ARENA_CURSOR.with(|v|v.get().is_some_and(|target|std::ptr::eq(target,cx)));
    if !enabled{return run(cx);}
    let before=cx.growth_requests();
    let result=run(cx);
    let after=cx.growth_requests();
    if after>before{
        ARENA_FIELD_RANGES.with(|v|v.borrow_mut().as_mut().unwrap().push(
            ArenaFieldRangeForTest{field,first:before+1,last:after,succeeded:result.is_ok()}));
    }
    result
}
// All reached node/key allocation requests; first/last and actual field-
// category/site/phase representatives for potentially large deep value walks.
#[cfg(test)]
pub(crate) fn selected_initialization_faults_for_test(
    trace:&[ArenaGrowthForTest],ranges:&[ArenaFieldRangeForTest],
)->Vec<usize>{
    let mut selected=Vec::new();
    let mut classes=Vec::new();
    for (i,m) in trace.iter().enumerate(){
        let field=ranges.iter().filter(|r|r.first<=m.ordinal&&m.ordinal<=r.last)
            .min_by_key(|r|r.last-r.first).map(|r|r.field).unwrap_or("arena");
        let field=match field{
            "layer"|"before_data"|"after_data"|"before_schema"|"after_schema"|"business_projection"|"original_events"|"capture_program"|"prior_snapshot"=>"digest",
            "auxiliary.id"|"auxiliary.label"|"auxiliary.field.id"|"auxiliary.field.label"=>"auxiliary.identifier",
            other=>other,
        };
        let class=(m.stage,m.site,field);
        let first=!classes.contains(&class);
        if first{classes.push(class);}
        if i==0||i+1==trace.len()||first||matches!(m.stage,"insert"|"insert-key"|"clone-backing"|"clone-key"){
            selected.push(i);
        }
    }
    selected
}
#[cfg(test)]
pub(crate) fn with_arena_growths_for_test<T>(cx:&mut AllocationContext,run:impl FnOnce(&mut AllocationContext)->T)->(T,Vec<ArenaGrowthForTest>){
    struct Clear;
    impl Drop for Clear{fn drop(&mut self){
        ARENA_GROWTHS.with(|v|{v.borrow_mut().take();});
        ARENA_SELECTED_EXTERNAL.with(|v|v.set(None));
        ARENA_FOREIGN_BINDS.with(|v|v.set(0));
        ARENA_RESTORED_MOVES.with(|v|v.set(0));
    }}
    ARENA_GROWTHS.with(|v|{assert!(v.borrow().is_none());v.replace(Some(Vec::new()));});
    let _clear=Clear;
    ARENA_SELECTED_EXTERNAL.with(|v|{assert!(v.replace(Some(cx as *const AllocationContext)).is_none());});
    let result=run(cx);
    let foreign_binds=ARENA_FOREIGN_BINDS.with(|v|v.get());
    eprintln!("P5_REGISTRY_ARENA_OBSERVATION foreign_binds={foreign_binds} caller_growths={}",cx.growth_requests());
    (result,ARENA_GROWTHS.with(|v|v.borrow_mut().take().unwrap()))
}
#[cfg(test)]
pub(crate) struct ArenaCursorObservation(bool);
#[cfg(test)]
pub(crate) fn bind_arena_cursor_for_test(external:*const AllocationContext,cx:&AllocationContext)->ArenaCursorObservation{
    if !ARENA_GROWTHS.with(|v|v.borrow().is_some()){return ArenaCursorObservation(false);}
    // Explicitly select the supplied caller's cursor. Locked loads and
    // committed retry archive checks may independently reconstruct history.
    // Their real binds are counted separately, never in the caller's trace.
    // Addresses are compared only, never dereferenced.
    if !ARENA_SELECTED_EXTERNAL.with(|v|v.get().is_some_and(|target|std::ptr::eq(target,external))){
        ARENA_FOREIGN_BINDS.with(|v|v.set(v.get()+1));
        return ArenaCursorObservation(false);
    }
    ArenaCursorObservation(ARENA_CURSOR.with(|v|if v.get().is_none(){
        v.set(Some(cx as *const AllocationContext));true
    }else{false}))
}
#[cfg(test)]
impl Drop for ArenaCursorObservation{
    fn drop(&mut self){if self.0{
        ARENA_CURSOR.with(|v|v.set(None));
        let pending=ARENA_MOVED_GROWTHS.with(|v|v.replace(None));
        if !std::thread::panicking(){assert!(pending.is_none(),"real replay must restore its lent registry cursor");}
    }}

}
// Lifecycle replay temporarily moves the whole ProofMeter. The real replay
// validates existing recipe history and does not insert/clone a registry;
// assert this at the actual move and restoration while observation is armed.
#[cfg(test)]
pub(crate) fn observe_moved_arena_cursor_for_test(placeholder:&AllocationContext,live:&AllocationContext){
    if ARENA_CURSOR.with(|v|v.get().is_some_and(|target|std::ptr::eq(target,placeholder))){
        assert_eq!(placeholder.growth_requests(),0);
        assert!(ARENA_MOVED_GROWTHS.with(|v|v.replace(Some(live.growth_requests()))).is_none());
        eprintln!("P5_REGISTRY_CURSOR_MOVE live_growths={} placeholder_growths=0",live.growth_requests());
    }
}
#[cfg(test)]
pub(crate) fn observe_restored_arena_cursor_for_test(restored:&AllocationContext){
    if ARENA_CURSOR.with(|v|v.get().is_some_and(|target|std::ptr::eq(target,restored))){
        let before=ARENA_MOVED_GROWTHS.with(|v|v.replace(None)).expect("actual observed replay meter move");
        assert_eq!(restored.growth_requests(),before);
        ARENA_RESTORED_MOVES.with(|v|v.set(v.get()+1));
        eprintln!("P5_REGISTRY_CURSOR_RESTORE live_growths={} moved_growths=0",restored.growth_requests());
    }
}
#[cfg(test)]
pub(crate) fn restored_arena_moves_for_test()->usize{ARENA_RESTORED_MOVES.with(|v|v.get())}
#[cfg(test)]
pub(crate) fn arena_work<T,E>(
    stage:&'static str,cx:&mut AllocationContext,
    run:impl FnOnce(&mut AllocationContext)->Result<T,E>,
)->Result<T,E>{
    if !ARENA_CURSOR.with(|v|v.get().is_some_and(|target|std::ptr::eq(target,cx))){return run(cx);}
    let before=cx.growth_requests();
    // Observe the actual request at its live address, even when a caller
    // cursor was moved into a ProofMeter. This does not inject or reset it.
    let (result,requests)=super::observe_writer_growths_for_test(cx,run);
    let last=requests.len();
    ARENA_GROWTHS.with(|v|if let Some(out)=v.borrow_mut().as_mut(){
        for (i,(site,bytes)) in requests.into_iter().enumerate(){
            out.push(ArenaGrowthForTest{stage,ordinal:before+i+1,site,bytes,succeeded:result.is_ok()||i+1<last});
        }
    });
    result
}

type Link = Option<NonZeroUsize>;
fn link(index:usize)->Link { NonZeroUsize::new(index+1) }
fn index(value:NonZeroUsize)->usize {value.get()-1}
struct Node<K,V> {
    key:K,
    value:V,
    parent:Link,
    left:Link,
    right:Link,
    height:u8,
}

/// Only the actual backing storage grows; no separate heap node or owner map.
pub(crate) struct FallibleArenaMap<K,V> { nodes:Vec<Node<K,V>> }
impl<K:Ord,V> FallibleArenaMap<K,V>{
    pub(crate) const fn new()->Self {Self{nodes:Vec::new()}}
    pub(crate) fn len(&self)->usize {self.nodes.len()}
    #[cfg(test)]
    pub(crate) const fn node_bytes_for_test()->usize{mem::size_of::<Node<K,V>>()}
    #[cfg(test)]
    pub(crate) fn clear(&mut self){self.nodes.clear();}
    pub(crate) fn get(&self,key:&K)->Option<&V>{
        let mut next=if self.nodes.is_empty(){None}else{link(0)};
        while let Some(at)=next {
            let n=&self.nodes[index(at)];
            match key.cmp(&n.key) {
                Ordering::Equal=>return Some(&n.value),
                Ordering::Less=>next=n.left,
                Ordering::Greater=>next=n.right,
            }
        }
        None
    }
    pub(crate) fn contains_key(&self,key:&K)->bool{self.get(key).is_some()}
    pub(crate) fn get_key_value(&self,key:&K)->Option<(&K,&V)>{
        let mut next=if self.nodes.is_empty(){None}else{link(0)};
        while let Some(at)=next {
            #[cfg(test)]
            LOOKUP_VISITS.with(|v|if let Some(n)=v.get(){v.set(Some(n+1));});
            let n=&self.nodes[index(at)];
            match key.cmp(&n.key) {
                Ordering::Equal=>return Some((&n.key,&n.value)),
                Ordering::Less=>next=n.left,
                Ordering::Greater=>next=n.right,
            }
        }
        None
    }
    #[cfg(test)]
    pub(crate) fn observed_lookup_for_test(&self,key:&K)->(Option<(&K,&V)>,usize){
        struct Reset;
        impl Drop for Reset{fn drop(&mut self){LOOKUP_VISITS.with(|v|v.set(None));}}
        LOOKUP_VISITS.with(|v|assert!(v.replace(Some(0)).is_none()));
        let _reset=Reset;
        let found=self.get_key_value(key);
        (found,LOOKUP_VISITS.with(|v|v.get().unwrap()))
    }
    fn height(&self,link:Link)->u8{link.map(|at|self.nodes[index(at)].height).unwrap_or(0)}
    fn update_height(&mut self,r:usize){
        let height=1+self.height(self.nodes[r].left).max(self.height(self.nodes[r].right));
        self.nodes[r].height=height;
    }
    fn balance(&self,r:usize)->i16{
        i16::from(self.height(self.nodes[r].left))-i16::from(self.height(self.nodes[r].right))
    }
    fn set_parent(&mut self,child:Link,parent:usize){
        if let Some(child)=child {self.nodes[index(child)].parent=link(parent);}
    }
    // Rotate in place, swapping the actual node owners so the parent above
    // continues to point at r. No temporary allocation, clone or index search.
    fn rotate_left(&mut self,r:usize){
        #[cfg(test)]
        ROTATIONS.with(|v|if let Some(n)=v.get(){v.set(Some(n+1));});
        let s=index(self.nodes[r].right.expect("right-heavy AVL node"));
        let a=self.nodes[r].left;
        let b=self.nodes[s].left;
        let c=self.nodes[s].right;
        let parent=self.nodes[r].parent;
        self.nodes.swap(r,s);
        self.nodes[r].parent=parent;
        self.nodes[r].left=link(s);
        self.nodes[r].right=c;
        self.nodes[s].parent=link(r);
        self.nodes[s].left=a;
        self.nodes[s].right=b;
        self.set_parent(a,s);
        self.set_parent(b,s);
        self.set_parent(c,r);
        self.update_height(s);
        self.update_height(r);
    }
    fn rotate_right(&mut self,r:usize){
        #[cfg(test)]
        ROTATIONS.with(|v|if let Some(n)=v.get(){v.set(Some(n+1));});
        let s=index(self.nodes[r].left.expect("left-heavy AVL node"));
        let a=self.nodes[s].left;
        let b=self.nodes[s].right;
        let c=self.nodes[r].right;
        let parent=self.nodes[r].parent;
        self.nodes.swap(r,s);
        self.nodes[r].parent=parent;
        self.nodes[r].left=a;
        self.nodes[r].right=link(s);
        self.nodes[s].parent=link(r);
        self.nodes[s].left=b;
        self.nodes[s].right=c;
        self.set_parent(a,r);
        self.set_parent(b,s);
        self.set_parent(c,s);
        self.update_height(s);
        self.update_height(r);
    }
    fn rebalance(&mut self,mut next:Link){
        while let Some(at)=next {
            let r=index(at);
            self.update_height(r);
            if self.balance(r)>1 {
                let left=index(self.nodes[r].left.expect("left-heavy node"));
                if self.balance(left)<0 {self.rotate_left(left);}
                self.rotate_right(r);
            } else if self.balance(r) < -1 {
                let right=index(self.nodes[r].right.expect("right-heavy node"));
                if self.balance(right)>0 {self.rotate_right(right);}
                self.rotate_left(r);
            }
            next=self.nodes[r].parent;
        }
    }
    fn grow(&mut self,cx:&mut AllocationContext)->Result<(),AllocationFailure>{
        let len=self.nodes.len();
        let cap=self.nodes.capacity();
        if len<cap{return Ok(())}
        let target=next_capacity(cap,cx)?;
        #[cfg(test)]
        return arena_work("insert",cx,|cx|try_reserve(&mut self.nodes,target-len,cx,AllocationSite::OrderedMap));
        #[cfg(not(test))]
        try_reserve(&mut self.nodes,target-len,cx,AllocationSite::OrderedMap)
    }
    /// Duplicate replacement retains the original key and cannot grow.
    /// A vacant insertion first reserves actual geometric backing storage.
    pub(crate) fn try_insert(&mut self,key:K,value:V,cx:&mut AllocationContext)->Result<Option<V>,AllocationFailure>{
        if self.nodes.is_empty(){
            self.grow(cx)?;
            self.nodes.push(Node{key,value,parent:None,left:None,right:None,height:1});
            return Ok(None)
        }
        let mut r=0;
        let (parent,side)=loop{
            let side=key.cmp(&self.nodes[r].key);
            let child=match side{
                Ordering::Equal=>return Ok(Some(mem::replace(&mut self.nodes[r].value,value))),
                Ordering::Less=>self.nodes[r].left,
                Ordering::Greater=>self.nodes[r].right,
            };
            match child {Some(at)=>r=index(at),None=>break(r,side)}
        };
        self.grow(cx)?;
        let next=self.nodes.len();
        self.nodes.push(Node{key,value,parent:link(parent),left:None,right:None,height:1});
        match side{
            Ordering::Less=>self.nodes[parent].left=link(next),
            Ordering::Greater=>self.nodes[parent].right=link(next),
            Ordering::Equal=>unreachable!("vacant insertion"),
        }
        self.rebalance(link(parent));
        Ok(None)
    }
    pub(crate) fn try_insert_copy_key(
        &mut self,key:&K,cx:&mut AllocationContext,
        copy:impl FnOnce(&K,&mut AllocationContext)->Result<K,AllocationFailure>,
        value:impl FnOnce()->V,
    )->Result<Option<V>,AllocationFailure>{
        #[cfg(test)]
        let key=arena_work("insert-key",cx,|cx|copy(key,cx))?;
        #[cfg(not(test))]
        let key=copy(key,cx)?;
        self.try_insert(key,value(),cx)
    }
    /// Copy actual backing storage once, preserving the source's physical
    /// topology. The caller supplies the real key and value ownership operations.
    pub(crate) fn try_clone_with(
        &self,cx:&mut AllocationContext,
        mut key:impl FnMut(&K,&mut AllocationContext)->Result<K,AllocationFailure>,
        mut value:impl FnMut(&V)->V,
    )->Result<Self,AllocationFailure>{
        let mut nodes=Vec::new();
        #[cfg(test)]
        arena_work("clone-backing",cx,|cx|try_reserve(&mut nodes,self.nodes.len(),cx,AllocationSite::OrderedMap))?;
        #[cfg(not(test))]
        try_reserve(&mut nodes,self.nodes.len(),cx,AllocationSite::OrderedMap)?;
        for n in &self.nodes {
            #[cfg(test)]
            let copied_key=arena_work("clone-key",cx,|cx|key(&n.key,cx))?;
            #[cfg(not(test))]
            let copied_key=key(&n.key,cx)?;
            nodes.push(Node{key:copied_key,value:value(&n.value),parent:n.parent,left:n.left,right:n.right,height:n.height});
        }
        Ok(Self{nodes})
    }
    /// The value owner is fallible too, without changing the shallow-copy
    /// behavior of the proof and execution-recipe arenas.
    pub(crate) fn try_insert_deep_value<E:From<AllocationFailure>>(
        &mut self,key:K,cx:&mut AllocationContext,
        value:impl FnOnce(&mut AllocationContext)->Result<V,E>,
    )->Result<Option<V>,E>{
        #[cfg(test)]
        let value=arena_work("insert-value",cx,value)?;
        #[cfg(not(test))]
        let value=value(cx)?;
        Ok(self.try_insert(key,value,cx)?)
    }
    pub(crate) fn try_insert_deep_copy_key<E:From<AllocationFailure>>(
        &mut self,key:&K,cx:&mut AllocationContext,
        copy:impl FnOnce(&K,&mut AllocationContext)->Result<K,AllocationFailure>,
        value:impl FnOnce(&mut AllocationContext)->Result<V,E>,
    )->Result<Option<V>,E>{
        #[cfg(test)]
        let key=arena_work("insert-key",cx,|cx|copy(key,cx))?;
        #[cfg(not(test))]
        let key=copy(key,cx)?;
        self.try_insert_deep_value(key,cx,value)
    }
    pub(crate) fn try_clone_deep_with<E:From<AllocationFailure>>(
        &self,cx:&mut AllocationContext,
        mut key:impl FnMut(&K,&mut AllocationContext)->Result<K,AllocationFailure>,
        mut value:impl FnMut(&V,&mut AllocationContext)->Result<V,E>,
    )->Result<Self,E>{
        let mut nodes=Vec::new();
        #[cfg(test)]
        arena_work("clone-backing",cx,|cx|try_reserve(&mut nodes,self.nodes.len(),cx,AllocationSite::OrderedMap))?;
        #[cfg(not(test))]
        try_reserve(&mut nodes,self.nodes.len(),cx,AllocationSite::OrderedMap)?;
        for n in &self.nodes{
            #[cfg(test)]
            let copied_key=arena_work("clone-key",cx,|cx|key(&n.key,cx))?;
            #[cfg(not(test))]
            let copied_key=key(&n.key,cx)?;
            #[cfg(test)]
            let copied_value=arena_work("clone-value",cx,|cx|value(&n.value,cx))?;
            #[cfg(not(test))]
            let copied_value=value(&n.value,cx)?;
            nodes.push(Node{key:copied_key,value:copied_value,parent:n.parent,left:n.left,right:n.right,height:n.height});
        }
        Ok(Self{nodes})
    }
    pub(crate) fn iter(&self)->ArenaEntries<'_,K,V>{
        let start=if self.nodes.is_empty(){None}else{Some(entry_leftmost(&self.nodes,0))};
        ArenaEntries{nodes:&self.nodes,next:start.and_then(link),remaining:self.nodes.len()}
    }
    #[cfg(test)]
    pub(crate) fn observed_iter_for_test(&self)->(ArenaEntries<'_,K,V>,usize){observe_entry_edges(||self.iter())}
    pub(crate) fn values(&self)->ArenaValues<'_,K,V>{
        let start=if self.nodes.is_empty(){None}else{Some(leftmost(&self.nodes,0))};
        ArenaValues{nodes:&self.nodes,next:start.and_then(link),remaining:self.nodes.len()}
    }
    #[cfg(test)]
    pub(crate) fn get_mut(&mut self,key:&K)->Option<&mut V>{
        let mut next=if self.nodes.is_empty(){None}else{link(0)};
        while let Some(at)=next {
            let n=&self.nodes[index(at)];
            match key.cmp(&n.key){
                Ordering::Equal=>return Some(&mut self.nodes[index(at)].value),
                Ordering::Less=>next=n.left,
                Ordering::Greater=>next=n.right,
            }
        }
        None
    }
    #[cfg(test)]
    pub(crate) fn remove_for_test(&mut self,key:&K)->Option<V>{
        let mut replacement=Self::new();
        let mut removed=None;
        let mut cx=AllocationContext::new();
        for n in mem::take(&mut self.nodes){
            if &n.key==key{removed=Some(n.value);}
            else{replacement.try_insert(n.key,n.value,&mut cx).expect("fixture arena allocation");}
        }
        *self=replacement;
        removed
    }

}
fn next_capacity(cap:usize,cx:&mut AllocationContext)->Result<usize,AllocationFailure>{
    if cap==0{Ok(1)}else{cap.checked_mul(2).ok_or_else(||cx.record(AllocationFailureKind::CapacityOverflow,AllocationSite::OrderedMap,None))}
}
fn leftmost<K,V>(nodes:&[Node<K,V>],mut at:usize)->usize{
    while let Some(left)=nodes[at].left {at=index(left);}
    at
}
// Only the new entry iterator is instrumented; proof values retain the
// previous direct traversal and value-only transport.
fn entry_leftmost<K,V>(nodes:&[Node<K,V>],mut at:usize)->usize{
    while let Some(left)=nodes[at].left {
        #[cfg(test)]
        record_entry_edge();
        at=index(left);
    }
    at
}
#[cfg(test)]
fn record_entry_edge(){ENTRY_EDGES.with(|v|if let Some(n)=v.get(){v.set(Some(n+1));});}
#[cfg(test)]
fn observe_entry_edges<T>(run:impl FnOnce()->T)->(T,usize){
    struct Reset;
    impl Drop for Reset{fn drop(&mut self){ENTRY_EDGES.with(|v|v.set(None));}}
    ENTRY_EDGES.with(|v|assert!(v.replace(Some(0)).is_none()));
    let _reset=Reset;
    let result=run();
    (result,ENTRY_EDGES.with(|v|v.get().unwrap()))
}
/// Parent-linked inorder successor; each edge is traversed at most twice.
pub(crate) struct ArenaEntries<'a,K,V>{nodes:&'a [Node<K,V>],next:Link,remaining:usize}
impl<'a,K,V> Iterator for ArenaEntries<'a,K,V>{
    type Item=(&'a K,&'a V);
    fn next(&mut self)->Option<Self::Item>{
        let at=index(self.next?);
        let n=&self.nodes[at];
        self.next=if let Some(right)=n.right {
            #[cfg(test)]
            record_entry_edge();
            link(entry_leftmost(self.nodes,index(right)))
        }else{
            let mut child=at;
            let mut parent=n.parent;
            while let Some(p)=parent {
                #[cfg(test)]
                record_entry_edge();
                let i=index(p);
                if self.nodes[i].left==link(child){break;}
                child=i;
                parent=self.nodes[i].parent;
            }
            parent
        };
        self.remaining-=1;
        Some((&n.key,&n.value))
    }
    fn size_hint(&self)->(usize,Option<usize>){(self.remaining,Some(self.remaining))}
}
#[cfg(test)]
impl<'a,K,V> ArenaEntries<'a,K,V>{
    pub(crate) fn observed_next_for_test(&mut self)->(Option<(&'a K,&'a V)>,usize){observe_entry_edges(||self.next())}
}
impl<K,V> ExactSizeIterator for ArenaEntries<'_,K,V>{}
impl<K,V> std::iter::FusedIterator for ArenaEntries<'_,K,V>{}
pub(crate) struct ArenaValues<'a,K,V>{nodes:&'a [Node<K,V>],next:Link,remaining:usize}
impl<'a,K,V> Iterator for ArenaValues<'a,K,V>{
    type Item=&'a V;
    fn next(&mut self)->Option<Self::Item>{
        let at=index(self.next?);
        let n=&self.nodes[at];
        self.next=if let Some(right)=n.right {
            link(leftmost(self.nodes,index(right)))
        }else{
            let mut child=at;
            let mut parent=n.parent;
            while let Some(p)=parent {
                let i=index(p);
                if self.nodes[i].left==link(child){break;}
                child=i;
                parent=self.nodes[i].parent;
            }
            parent
        };
        self.remaining-=1;
        Some(&n.value)
    }
    fn size_hint(&self)->(usize,Option<usize>){(self.remaining,Some(self.remaining))}
}
impl<K,V> ExactSizeIterator for ArenaValues<'_,K,V>{}
impl<K,V> std::iter::FusedIterator for ArenaValues<'_,K,V>{}

#[cfg(test)]
impl<K:Ord,V> std::ops::Index<&K> for FallibleArenaMap<K,V>{
    type Output=V;
    fn index(&self,key:&K)->&V{self.get(key).expect("fixture arena key")}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell,collections::BTreeMap,rc::Rc};
    fn check<K:Ord,V>(map:&FallibleArenaMap<K,V>)->u8{
        fn visit<K:Ord,V>(nodes:&[Node<K,V>],at:usize,parent:Link,low:Option<&K>,high:Option<&K>,seen:&mut [bool])->u8{
            assert!(!seen[at]);seen[at]=true;
            let n=&nodes[at];assert_eq!(n.parent,parent);
            assert!(low.is_none_or(|low|low<&n.key)&&high.is_none_or(|high|&n.key<high));
            let left=n.left.map(|i|visit(nodes,index(i),link(at),low,Some(&n.key),seen)).unwrap_or(0);
            let right=n.right.map(|i|visit(nodes,index(i),link(at),Some(&n.key),high,seen)).unwrap_or(0);
            assert!(left.abs_diff(right)<=1);assert_eq!(n.height,1+left.max(right));n.height
        }
        if map.nodes.is_empty(){return 0}
        let mut seen=vec![false;map.len()];
        let height=visit(&map.nodes,0,None,None,None,&mut seen);
        assert!(seen.into_iter().all(|b|b));
        height
    }
    #[derive(Clone)]
    struct Key(usize,Rc<Cell<usize>>);
    impl PartialEq for Key{fn eq(&self,other:&Self)->bool{self.0==other.0}}
    impl Eq for Key{}
    impl PartialOrd for Key{fn partial_cmp(&self,other:&Self)->Option<Ordering>{Some(self.cmp(other))}}
    impl Ord for Key{fn cmp(&self,other:&Self)->Ordering{self.1.set(self.1.get()+1);self.0.cmp(&other.0)}}
    #[test]
    fn avl_arena_order_balance_geometric_growth_and_duplicate(){
        let counts=Rc::new(Cell::new(0));
        for order in [(0..512).collect::<Vec<_>>(),(0..512).rev().collect(),(0..512).map(|i|(i*173)%512).collect()]{
            let mut cx=AllocationContext::new();
            let mut arena=FallibleArenaMap::new();
            let mut oracle=BTreeMap::new();
            assert_eq!(arena.values().len(),0);
            for k in order {
                counts.set(0);
                ROTATIONS.with(|v|v.set(Some(0)));
                assert_eq!(arena.try_insert(Key(k,counts.clone()),k*2,&mut cx).unwrap(),oracle.insert(k,k*2));
                assert!(ROTATIONS.with(|v|v.replace(None).unwrap())<=2);
                assert!(counts.get()<=20);
                assert!(check(&arena)<=14);
            }
            assert_eq!(cx.growth_requests(),10);
            assert_eq!(arena.values().copied().collect::<Vec<_>>(),oracle.values().copied().collect::<Vec<_>>());
            let duplicate_counter=Rc::new(Cell::new(0));
            assert_eq!(arena.try_insert(Key(123,duplicate_counter.clone()),999,&mut cx).unwrap(),Some(246));
            assert_eq!(arena.get(&Key(123,counts.clone())),Some(&999));
            assert!(Rc::ptr_eq(&arena.nodes.iter().find(|n|n.key.0==123).unwrap().key.1,&counts));
            assert_eq!(cx.growth_requests(),10);
            check(&arena);
        }
    }
    #[test]
    fn avl_arena_actual_drop_and_partial_clone_release_and_capacity_arithmetic(){
        struct Tracked(Rc<Cell<usize>>);
        impl Drop for Tracked{fn drop(&mut self){self.0.set(self.0.get()+1);}}
        let drops=Rc::new(Cell::new(0));
        let mut arena=FallibleArenaMap::new();
        let mut cx=AllocationContext::fail_nth_growth(NonZeroUsize::new(2).unwrap(),false);
        arena.try_insert(1,Tracked(drops.clone()),&mut cx).unwrap();
        assert!(arena.try_insert(2,Tracked(drops.clone()),&mut cx).is_err());
        assert_eq!(drops.get(),1);
        assert_eq!(arena.len(),1);
        arena.try_insert(2,Tracked(drops.clone()),&mut cx).unwrap();
        let old=arena.try_insert(1,Tracked(drops.clone()),&mut cx).unwrap().unwrap();
        assert_eq!(drops.get(),1);
        drop(old);assert_eq!(drops.get(),2);
        drop(arena);assert_eq!(drops.get(),4);

        let mut original=FallibleArenaMap::new();
        let owners=(0..4).map(std::sync::Arc::new).collect::<Vec<_>>();
        let mut fresh=AllocationContext::new();
        for (i,owner) in owners.iter().enumerate(){original.try_insert(format!("key-{i}"),owner.clone(),&mut fresh).unwrap();}
        for ordinal in 2..=5{
            let mut fault=AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(),true);
            assert!(original.try_clone_with(&mut fault,
                |key,cx|super::super::try_copy_str(key,cx,AllocationSite::String),std::sync::Arc::clone).is_err());
            assert!(owners.iter().all(|owner|std::sync::Arc::strong_count(owner)==2));
        }
        let mut overflow=AllocationContext::new();
        let err=next_capacity(usize::MAX,&mut overflow).unwrap_err();
        assert_eq!((err.kind,err.site,err.requested_bytes),(AllocationFailureKind::CapacityOverflow,AllocationSite::OrderedMap,None));
        assert_eq!(overflow.growth_requests(),0);
        assert_eq!(overflow.first_failure(),Some(err));
        assert_eq!(next_capacity(0,&mut overflow).unwrap(),1);
    }

    #[test]
    fn avl_arena_growth_clone_faults_preserve_owners_and_retry(){
        let strings=(0..17).map(|i|format!("key-{i:02}")).collect::<Vec<_>>();
        let mut probe=FallibleArenaMap::new();let mut cx=AllocationContext::new();
        for (i,k) in strings.iter().enumerate(){probe.try_insert(k.clone(),i,&mut cx).unwrap();}
        let growths=cx.growth_requests();
        assert_eq!(growths,6);
        for ordinal in 1..=growths{
            for sticky in [false,true]{
                let mut map=FallibleArenaMap::new();
                let mut fault=AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(),sticky);
                let mut failed=false;
                for (i,k) in strings.iter().enumerate(){
                    match map.try_insert(k.clone(),i,&mut fault){
                        Ok(None)=>{},
                        Err(e)=>{
                            assert_eq!(e.kind,AllocationFailureKind::Injected);
                            assert_eq!(e.site,AllocationSite::OrderedMap);
                            assert_eq!(map.len(),i);check(&map);
                            assert_eq!(map.values().copied().collect::<Vec<_>>(),(0..i).collect::<Vec<_>>());
                            let mut fresh=AllocationContext::new();
                            if sticky{
                                assert!(map.try_insert(k.clone(),i,&mut fault).is_err());
                                map.try_insert(k.clone(),i,&mut fresh).unwrap();
                                for (j,k) in strings.iter().enumerate().skip(i+1){map.try_insert(k.clone(),j,&mut fresh).unwrap();}
                            }else{
                                map.try_insert(k.clone(),i,&mut fault).unwrap();
                                for (j,k) in strings.iter().enumerate().skip(i+1){map.try_insert(k.clone(),j,&mut fault).unwrap();}
                            }
                            failed=true;break;
                        },
                        _=>panic!("unexpected duplicate"),
                    }
                }
                assert!(failed);check(&map);assert_eq!(map.values().copied().collect::<Vec<_>>(),(0..17).collect::<Vec<_>>());
            }
        }
        let copy=|key:&String,cx:&mut AllocationContext|super::super::try_copy_str(key,cx,AllocationSite::String);
        let mut cx=AllocationContext::new();
        let cloned=probe.try_clone_with(&mut cx,copy,|v|*v).unwrap();
        assert_eq!(cx.growth_requests(),18);
        check(&cloned);
        for at in 1..=18 {
            let mut cx=AllocationContext::fail_nth_growth(NonZeroUsize::new(at).unwrap(),false);
            let e=probe.try_clone_with(&mut cx,copy,|v|*v).err().unwrap();
            assert_eq!(e.site,if at==1{AllocationSite::OrderedMap}else{AllocationSite::String});
            assert_eq!(e.kind,AllocationFailureKind::Injected);
            let retry=probe.try_clone_with(&mut cx,copy,|v|*v).unwrap();
            check(&retry);check(&probe);
            assert_eq!(retry.values().copied().collect::<Vec<_>>(),probe.values().copied().collect::<Vec<_>>());
        }
    }
}
