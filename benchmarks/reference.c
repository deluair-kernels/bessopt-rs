// Same monotone-run compression, clipped state update and three-point stack.
#include <math.h>
#include <stdio.h>
#include <time.h>

enum { HOURS=8760, REGIONS=2, CASES=24 };
static double requests[REGIONS][HOURS], runs[HOURS], stack[HOURS+1];
static double out[REGIONS][CASES];

static double damage(int count, double duration) {
    double top=.5, sum=0, scale=1/duration;
    int n=0;
    for(int i=0;i<count;i++){
        double v=fmin(1.,fmax(0.,top+runs[i]*scale));
        while(n>0){
            double d=top-stack[n-1];
            if(fabs(d)>fabs(v-top)) break;
            if(n==1){
                sum+=.5*d*d;
                n=0;
                break;
            }
            sum+=d*d;
            n-=2;
            top=stack[n];
        }
        stack[n++]=top;
        top=v;
    }
    while(n>0){
        double d=top-stack[--n];
        sum+=.5*d*d;
        top=stack[n];
    }
    return sum;
}

static long long now(void){
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC,&t);
    return 1000000000LL*t.tv_sec+t.tv_nsec;
}
int main(void){
    if(fread(requests,sizeof(requests),1,stdin)!=1)return 1;
    for(int rep=0;rep<12;rep++){
        __asm__ volatile("" ::: "memory");
        long long start=now();
        for(int r=0;r<REGIONS;r++){
            int n=0;
            double run=0;
            for(int i=0;i<HOURS;i++){
                double x=requests[r][i];
                if(!isfinite(x))return 2;
                if(x==0)continue;
                if(run!=0 && (x>0)!=(run>0)){
                    runs[n++]=run;
                    run=0;
                }
                run+=x;
            }
            runs[n++]=run;
            for(int i=0;i<CASES;i++)out[r][i]=damage(n,1.+.5*i);
        }
        __asm__ volatile("" ::: "memory");
        long long ns=now()-start;
        if(rep>=3){
            printf("%lld",ns);
            for(int r=0;r<REGIONS;r++)
                for(int i=0;i<CASES;i++)printf(" %.17g",out[r][i]);
            puts("");
        }
    }
}
