"""Generate nominal trees and execute all paths with concrete Python resources."""
import random
from copy import deepcopy
from model import Invalid, require


class Heap:
    def __init__(self, fields):
        self.fields = fields
        self.memory = {}
        self.refs = {}
        self.owners = {}
        self.scopes = []
        self.serial = 0

    def resolve(self, p):
        base, sep, index = p.partition('[')
        if sep:
            require(index in ('i]', 'j]') and self.fields.get(base) in ('ListInt','ListBool'))
        return [f for f in self.fields if f==base or f.startswith(base+'.')]

    def access(self, p, write):
        cells = self.resolve(p)
        require(cells and all(c in self.memory for c in cells))
        ids = {self.memory[c] for c in cells}
        for borrowed, exclusive in self.refs.values():
            require(not (write or exclusive) or borrowed.isdisjoint(ids))
        return ids

    def remove(self, key):
        self.access(key, True)
        for f in self.resolve(key):
            del self.owners[self.memory.pop(f)]

    def step(self, op, args):
        p = args[-1]
        if op=='open':
            self.scopes.append(p)
        elif op=='close':
            require(self.scopes.pop()==p)
            for f in list(self.memory):
                if self.owners[self.memory[f]]==p:
                    self.remove(f)
        elif op in ('init','alloc'):
            require(op=='init' or self.scopes)
            for f in self.resolve(p):
                require(f not in self.memory)
                self.serial += 1
                self.memory[f] = self.serial
                self.owners[self.serial] = self.scopes[-1] if op=='alloc' else None
        elif op=='move':
            src = args[0]
            self.access(src,True)
            require(self.fields[src]==self.fields[p] and p not in self.memory)
            self.memory[p] = self.memory.pop(src)
        elif op=='drop':
            self.remove(p)
        elif op in ('mut','share'):
            self.refs[args[0]] = (self.access(p, op=='mut'), op=='mut')
        elif op in ('use','end'):
            require(p in self.refs and self.refs[p][0] <= self.owners.keys())
            if op=='end':
                del self.refs[p]
        elif op in ('write','read','push'):
            require(op!='push' or self.fields[p] in ('ListInt','ListBool'))
            self.access(p,op!='read')
        else:
            raise ValueError(op)


def accepts(fields, ops):
    # Concrete branch enumeration, no memoization. Only the generated finite grammar.
    active = [(0,Heap(fields),{})]
    try:
        while active:
            pc, h, counters = active.pop()
            while True:
                op,*args = ops[pc].split()
                pc += 1
                if op in ('err','ok'):
                    require(not h.memory and not h.refs and not h.scopes and not h.owners)
                    break
                if op in ('if','raise'):
                    active.append((int(args[0]),deepcopy(h),counters.copy()))
                elif op=='goto':
                    pc = int(args[0])
                elif op=='repeat':
                    n = counters.setdefault(pc,int(args[0]))
                    if n:
                        counters[pc] = n-1
                        pc = int(args[1])
                    else:
                        del counters[pc]
                else:
                    h.step(op,args)
        return True
    except Invalid:
        return False


def generate(seed,count):
    rng = random.Random(seed)
    for _ in range(count):
        declarations,fields = [],{}
        def layout(path,depth):
            children=[]
            for i in range(rng.randint(2,4)):
                key = f'f{i}'
                full = path+'.'+key
                if depth and (i==0 or (i==1 and rng.random()<.28)):
                    ty = layout(full,depth-1)
                else:
                    ty = rng.choice(['Resource','ListInt','ListBool','String','Local'])
                    if not fields:
                        ty = rng.choice(['ListInt','ListBool'])
                    fields[full] = ty
                children.append(key+':'+ty)
            name = 'Node'+str(len(declarations))
            declarations.append('type '+name+' '+' '.join(children))
            return name
        root = layout('root',rng.randint(1,4))
        if len(fields)>60:
            continue
        p = rng.choice([k for k,t in fields.items() if t.startswith('List')])
        q = rng.choice([k for k in fields if k!=p])
        parent = p.rsplit('.',1)[0]
        fields['spare'] = fields[q] if rng.random()<.93 else 'Local'
        declarations += ['let root '+root, 'let spare '+fields['spare'], 'arg i Int','arg j Int']
        ops,labels = [],{}
        def label(s):
            labels[s]=str(len(ops))
        def emit(*instructions):
            ops.extend(instructions)
        emit('open outer','alloc root','open inner')
        emit(rng.choice(['share','mut'])+' loan@1 '+p+'[i]')
        emit('if $alt','move '+q+' spare')
        if rng.random()<.9:
            emit('move spare '+q)
        emit('goto $join')
        label('alt')
        emit(rng.choice(['read '+q,'write '+q,'use loan@1','read '+parent]))
        if rng.random()<.12:
            emit('end loan@1')
        label('join')
        emit('use loan@1','raise $unwind')
        label('cycle')
        emit('if $next',rng.choice(['read '+p+'[j]','write '+q,'use loan@1','read '+q]))
        label('next')
        if rng.random()<.22:
            emit(rng.choice(['write '+p+'[j]','push '+p,'drop '+parent,'mut other@1 '+parent]))
        emit('repeat '+str(rng.randint(1,3))+' $cycle','end loan@1','close inner',
             'push '+p,'read root','close outer','ok')
        label('unwind')
        if rng.random()<.87:
            emit('end loan@1')
        emit('close inner','close outer','err')
        resolved=[' '.join(labels[x[1:]] if x.startswith('$') else x for x in op.split()) for op in ops]
        yield 'v2 '+';'.join(declarations)+'|',fields,resolved
