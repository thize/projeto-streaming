// Simulated SDL samples and a pipe only. Never enumerate or inject input.
#define NOMINMAX
#include <windows.h>
#include <algorithm>
#include <stdexcept>
#include <cstdio>
#include <fcntl.h>
#include <io.h>
#include "extra_input.h"
int main(){
    _setmode(_fileno(stdout),_O_BINARY);
    Contacts points;
    Sensors sim;
    sim.live=sim.gyro=sim.touch=true;
    sim.pad=&sim;
    sim.update=[](){};
    sim.close=[](void*){};
    sim.connected=[](void*){return true;};
    sim.sample=[](void*,int sensor,float* out,int count){
        if(sensor!=2||count!=3)return false;
        out[0]=1;out[1]=-1;return true;
    };
    sim.finger=[](void*,int,int i,bool* active,float* x,float* y,float* pressure){
        *active=true;*x=i?.75f:.25f;*y=.5f;*pressure=i?1.f:.5f;return true;
    };
    sim.previous=GetTickCount64()-20;
    unsigned x=100,y=100;
    sim.poll(true,x,y,points);
    if(x<=100||y>=100||points.mask!=3)return 1;
    points.send(true,false);
    points.point(0,0,0,0,0);
    points.send(true,false);
    sim.poll(false,x,y,points);
    for(int i=0;i<5;i++)points.send(false,true);
    return sim.pad||points.mask||points.repeat?2:0;
}
