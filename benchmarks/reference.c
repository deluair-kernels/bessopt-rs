#include <stdio.h>
#include <stdlib.h>
#include <math.h>
#include <time.h>
#define N (1u << 20)
static double x[N+1];
static size_t stack[N+1];
static inline int tri(int i,int p) {return i%p < p-i%p ? i%p : p-i%p;}
static inline void push(size_t *len,size_t i,double *sum) {
    size_t n=*len;
    stack[n++]=i;
    while(n>=3){
        size_t a=stack[n-3],b=stack[n-2],c=stack[n-1];
        double d=x[b]-x[a];
        if(fabs(d)>fabs(x[c]-x[b]))break;
        *sum+=(n==3?0.5:1.0)*d*d;
        if(n==3){stack[0]=b;stack[1]=c;n=2;}
        else{stack[n-3]=c;n-=2;}
    }
    *len=n;
}
static double count(void){
    size_t n=1;
    stack[0]=0;
    double dir=0,sum=0;
    for(size_t i=1;i<=N;i++){
        double d=x[i]-x[i-1];
        if(d==0)continue;
        if(dir*d<0)push(&n,i-1,&sum);
        dir=d;
    }
    if(dir!=0)push(&n,N,&sum);
    for(size_t i=1;i<n;i++){
        double d=x[stack[i]]-x[stack[i-1]];
        sum+=0.5*d*d;
    }
    return sum;
}
static long long now(void){
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC,&t);
    return 1000000000LL*t.tv_sec+t.tv_nsec;
}
int main(void){
    for(int i=0;i<=(int)N;i++)
        x[i]=(tri(i,4096)+2*tri(i,238)+4*tri(i,30)+8*tri(i,6))/4096.;
    for(int run=0;run<12;run++){
        long long t=now();
        volatile double sum=count();
        long long ns=now()-t;
        if(run>=3)printf("%lld %.17f\n",ns,sum);
    }
    return 0;
}
