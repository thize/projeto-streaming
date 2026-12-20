#include "capture_route.h"
#include <cassert>
#include <cstdio>

int main() {
    for (unsigned before=0; before<32; ++before) {
        for (unsigned after=0; after<32; ++after) {
            CaptureRoute first;
            first.consider(before,true,true,true);
            assert(first.resolve()==before);
            CaptureRoute restart;
            for (unsigned i=0; i<32; ++i)
                restart.consider(i,true,i==after,i==after);
            assert(restart.resolve()==after);
            assert(restart.selector(60)=="output_idx="+std::to_string(after)+":framerate=60:draw_mouse=1");
        }
    }
    CaptureRoute removed;
    removed.consider(0,false,true,true);
    removed.consider(1,true,false,true);
    assert(removed.selector(30).empty());
    CaptureRoute replaced;
    replaced.consider(0,true,true,false);
    assert(!replaced.resolve());
    replaced.consider(1,true,true,true);
    assert(!replaced.resolve());
    CaptureRoute duplicate;
    duplicate.consider(0,true,true,true);
    duplicate.consider(1,true,true,true);
    assert(!duplicate.resolve());
    CaptureRoute invalid;
    invalid.consider(32,true,true,true);
    assert(!invalid.resolve());
    CaptureRoute normal;
    normal.consider(0,true,true,true);
    assert(normal.selector(14).empty() && normal.selector(145).empty());
    assert(!normal.selector(15).empty() && !normal.selector(144).empty());
    for(int fps=15;fps<=144;++fps){
        CaptureRecovery graph;
        graph.begin(3.0);
        assert(!graph.stalled(3.999));
        assert(graph.stalled(4.0));
        graph.received(5.0);
        assert(!graph.stalled(5.999));
        for(int attempt=1;attempt<=8;++attempt){
            assert(graph.available());
            assert(graph.retry()==attempt);
            graph.begin(6.0+attempt);
            for(int i=0;i<fps*3-1;++i){
                assert(graph.recheck(fps)==(i%fps==0));
                graph.submitted(fps);
            }
        }
        assert(!graph.available());
        graph.submitted(fps);
        assert(graph.available());
        assert(graph.retry()==1);
    }
    puts("OK 130 frame rates, stall threshold, identity recheck and bounded retries");
    puts("OK 1024 display routes, cursor, disconnection, replacement, ambiguity and limits");
}
